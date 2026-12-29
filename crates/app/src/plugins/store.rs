//! Finding, installing and updating extensions. GitHub is only asked when the
//! user is on the page of the extensions, or lets TurboCord look for updates of
//! those that are installed.

use super::{
    Changed, consent,
    lists::{self, Catalogue, List},
};
use crate::{
    i18n::{Lang, Text, Translate, extensions as t},
    overlay,
    shared::{AppExt, on_network, with_window},
    updates,
};
use anyhow::anyhow;
use gpui_kit::{Context, SharedString, prelude::*};
use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    sync::Arc,
};
use turbocord_plugin_host::{Error as HostError, Origin, Package, Permission, PluginHost, PluginInfo};
use turbocord_update::{Consent, Error, Fetcher, Pin, PluginCheck, PluginRelease, PublicKey, Repo};

/// What is going on for an extension, by identifier, or by repository before
/// its identifier is known.
#[derive(Clone)]
pub enum Job {
    Looking,
    Installing,
    Failed(SharedString),
}

/// A newer version of an installed extension.
#[derive(Clone)]
pub enum Offer {
    /// `reasons` is empty when nothing new has to be accepted.
    Version {
        release: Box<PluginRelease>,
        reasons: Vec<Consent>,
    },
    NeedsApp(semver::Version),
}

/// A package, and what the user has to agree to.
pub enum Candidate {
    Release { release: Box<PluginRelease>, reasons: Vec<Consent>, announced: bool },
    Local { package: Box<Package>, folder: PathBuf, missing: Vec<Permission> },
}

pub struct Store {
    host: Arc<PluginHost>,
    /// Those that are used, in order.
    pub lists: Vec<List>,
    /// A list being tried before it is kept.
    pub adding: Option<Job>,
    pub jobs: HashMap<String, Job>,
    pub offers: HashMap<String, Offer>,
}

/// Why something was not installed.
enum Failure {
    Update(Error),
    Host(HostError),
    /// The code inside asks for more than the signed list.
    Permissions,
    Other(anyhow::Error),
}

impl Failure {
    fn describe(&self, lang: Lang) -> SharedString {
        let known: Text = match self {
            Self::Update(Error::NotFound | Error::Status(404)) => t::ERROR_NOT_FOUND,
            Self::Update(Error::Http(_) | Error::Stalled | Error::Status(_) | Error::Truncated) => t::ERROR_NETWORK,
            Self::Update(Error::Signature | Error::Checksum | Error::PublicKey) => t::ERROR_SIGNATURE,
            Self::Permissions => t::ERROR_PERMISSIONS,
            Self::Host(HostError::OtherOrigin) => t::ERROR_ORIGIN,
            Self::Update(e) => return t::error(lang, e).into(),
            Self::Host(e) => return t::error(lang, e).into(),
            Self::Other(e) => return t::error(lang, format!("{e:#}")).into(),
        };
        known.get(lang).into()
    }
}

/// What was accepted when this extension was installed, to compare with.
fn pin(info: &PluginInfo) -> Option<Pin> {
    let Origin::Repository { repo, public_key: Some(key) } = &info.origin else { return None };
    Some(Pin {
        repo: repo.parse().ok()?,
        id: info.manifest.id.clone(),
        version: info.manifest.version.clone(),
        key: PublicKey::parse(key).ok()?,
        permissions: info.manifest.permissions.iter().map(ToString::to_string).collect(),
    })
}

/// Blocks for the compilation.
fn install(host: &PluginHost, bytes: Vec<u8>, release: &PluginRelease) -> Result<PluginInfo, Failure> {
    let package = Package::open(bytes, Some(release.sha256())).map_err(|e| Failure::Host(e.into()))?;
    let manifest = &package.manifest;
    let announced = &release.manifest.permissions;
    if manifest.id != release.manifest.id || manifest.permissions.iter().any(|p| !announced.contains(&p.to_string())) {
        return Err(Failure::Permissions);
    }
    let pin = release.pin();
    let consent = manifest.permissions.clone();
    let origin = Origin::Repository { repo: String::from(pin.repo), public_key: Some(pin.key.to_string()) };
    host.install(package, &consent, origin).map_err(Failure::Host)
}

impl Store {
    pub fn new(host: Arc<PluginHost>, cx: &mut Context<Self>) -> Self {
        let hub = cx.hub();
        cx.subscribe(&hub, |_, _, changed: &Changed, cx| {
            if matches!(changed, Changed::Status) {
                cx.notify();
            }
        })
        .detach();
        Self { host, lists: Vec::new(), adding: None, jobs: HashMap::new(), offers: HashMap::new() }
    }

    fn fetcher(&self, cx: &Context<Self>) -> Option<Fetcher> {
        updates::fetcher(cx)
    }

    /// How an extension is called, as far as it is known.
    pub fn name_of(&self, id: &str, language: &str) -> String {
        if let Some(info) = self.host.get(id) {
            return info.manifest.name.get(language).to_owned();
        }
        let listed = lists::offered(&self.lists).find(|(e, _)| e.id == id);
        listed.map_or_else(|| id.to_owned(), |(e, _)| e.name.get(language).to_owned())
    }

    /// The page of the extensions is on screen.
    pub fn opened(&mut self, cx: &mut Context<Self>) {
        self.adding = None;
        self.sync_lists(true, cx);
        self.look_for_updates(false, cx);
    }

    /// Follows the settings. `again`: also reads those that were read before.
    pub fn sync_lists(&mut self, again: bool, cx: &mut Context<Self>) {
        let wanted = cx.core().read(|s| lists::enabled(&s.settings.extensions));
        let mut former = std::mem::take(&mut self.lists);
        let mut to_read = Vec::new();
        for (repo, own) in wanted {
            let known = former.iter().position(|l| l.repo.is_beside(&repo)).map(|i| former.swap_remove(i));
            let list = known.unwrap_or(List { repo, own, catalogue: Catalogue::NotAsked });
            match list.catalogue {
                Catalogue::Loading => {}
                Catalogue::NotAsked => to_read.push(list.repo.clone()),
                _ if again => to_read.push(list.repo.clone()),
                _ => {}
            }
            self.lists.push(list);
        }
        for repo in to_read {
            self.load_list(repo, cx);
        }
        cx.notify();
    }

    pub fn load_list(&mut self, repo: Repo, cx: &mut Context<Self>) {
        let Some(fetcher) = self.fetcher(cx) else { return };
        let Some(list) = self.lists.iter_mut().find(|l| l.repo == repo) else { return };
        // What was read before stays on screen meanwhile.
        if !matches!(list.catalogue, Catalogue::Ready(_)) {
            list.catalogue = Catalogue::Loading;
        }
        let work = on_network(cx, {
            let repo = repo.clone();
            async move { fetcher.registry(&repo).await }
        });
        cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                // Removed meanwhile.
                let Some(list) = this.lists.iter_mut().find(|l| l.repo == repo) else { return };
                match found {
                    Ok(Ok(registry)) => list.catalogue = Catalogue::Ready(registry.plugins),
                    _ if matches!(list.catalogue, Catalogue::Ready(_)) => {}
                    Ok(Err(e)) => list.catalogue = Catalogue::Failed(lists::describe(&e)),
                    Err(_) => list.catalogue = Catalogue::Failed(t::ERROR_NETWORK),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Reads a list, and only keeps it if it is one.
    pub fn add_list(&mut self, repo: Repo, cx: &mut Context<Self>) {
        if matches!(self.adding, Some(Job::Looking)) {
            return;
        }
        let repo = repo.whole();
        if let Some(refused) = cx.core().read(|s| lists::refusal(&s.settings.extensions, &repo)) {
            self.adding = Some(Job::Failed(cx.t(refused)));
            return cx.notify();
        }
        let Some(fetcher) = self.fetcher(cx) else { return };
        self.adding = Some(Job::Looking);
        let work = on_network(cx, {
            let repo = repo.clone();
            async move { fetcher.registry(&repo).await }
        });
        cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                let failed = match found {
                    Ok(Ok(registry)) => {
                        let lang = cx.lang();
                        overlay::toast(t::list_added(lang, &repo, lists::size(lang, registry.plugins.len())), cx);
                        this.lists.push(List {
                            repo: repo.clone(),
                            own: false,
                            catalogue: Catalogue::Ready(registry.plugins),
                        });
                        cx.core().update_settings(|s| lists::add(&mut s.extensions, &repo));
                        this.sync_lists(false, cx);
                        None
                    }
                    Ok(Err(e)) => Some(lists::describe(&e)),
                    Err(_) => Some(t::ERROR_NETWORK),
                };
                this.adding = failed.map(|text| Job::Failed(cx.t(text)));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn finish(&mut self, job: String, failure: Option<Failure>, cx: &mut Context<Self>) {
        match failure {
            Some(failure) => {
                let text = failure.describe(cx.lang());
                tracing::warn!("extension {job}: {text}");
                self.jobs.insert(job, Job::Failed(text));
            }
            None => _ = self.jobs.remove(&job),
        }
        cx.notify();
    }

    /// Reads the last release of a repository, then asks for the agreement of
    /// the user. `key` is the one announced by the catalogue.
    pub fn look(&mut self, job: String, repo: Repo, key: Option<PublicKey>, cx: &mut Context<Self>) {
        let Some(fetcher) = self.fetcher(cx) else { return };
        if matches!(self.jobs.get(&job), Some(Job::Looking | Job::Installing)) {
            return;
        }
        self.jobs.insert(job.clone(), Job::Looking);
        let announced = key.is_some();
        let version = updates::current();
        let work = on_network(cx, async move { fetcher.check_plugin(&repo, None, key.as_ref(), &version).await });
        cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                let failure = match found {
                    Ok(Ok(PluginCheck::Update(release))) => {
                        Self::ask(job.clone(), release, Vec::new(), announced, cx);
                        None
                    }
                    Ok(Ok(PluginCheck::NeedsConsent(release, reasons))) => {
                        Self::ask(job.clone(), release, reasons, announced, cx);
                        None
                    }
                    Ok(Ok(PluginCheck::NeedsApp(version))) => {
                        let text = t::needs_app(cx.lang(), version);
                        this.jobs.insert(job, Job::Failed(text.into()));
                        cx.notify();
                        return;
                    }
                    Ok(Ok(PluginCheck::UpToDate)) => None,
                    Ok(Err(e)) => Some(Failure::Update(e)),
                    Err(e) => Some(Failure::Other(e)),
                };
                this.finish(job, failure, cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn ask(job: String, release: PluginRelease, reasons: Vec<Consent>, announced: bool, cx: &mut Context<Self>) {
        let candidate = Candidate::Release { release: Box::new(release), reasons, announced };
        with_window(cx, move |window, cx| consent::open(job, candidate, window, cx));
    }

    /// The user agreed to everything this release asks for.
    pub fn accept(&mut self, job: String, release: PluginRelease, reasons: Vec<Consent>, cx: &mut Context<Self>) {
        let Some(fetcher) = self.fetcher(cx) else { return };
        self.jobs.insert(job.clone(), Job::Installing);
        let host = self.host.clone();
        let update = !reasons.iter().any(|r| matches!(r, Consent::FirstInstall));
        let work = on_network(cx, async move {
            let bytes = fetcher.download_plugin(&release).await.map_err(Failure::Update)?;
            let installed = tokio::task::spawn_blocking(move || install(&host, bytes, &release)).await;
            installed.unwrap_or_else(|e| Err(Failure::Other(anyhow!(e))))
        });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |this, cx| match done {
                Ok(Ok(info)) => this.installed(job, &info, update, cx),
                Ok(Err(e)) => this.finish(job, Some(e), cx),
                Err(e) => this.finish(job, Some(Failure::Other(e)), cx),
            });
        })
        .detach();
        cx.notify();
    }

    fn installed(&mut self, job: String, info: &PluginInfo, update: bool, cx: &mut Context<Self>) {
        self.offers.remove(&info.manifest.id);
        let lang = cx.lang();
        let name = info.manifest.name.get(super::code(lang));
        let text = if update { t::updated(lang, name, &info.manifest.version) } else { t::installed(lang, name) };
        overlay::toast(text, cx);
        self.finish(job, None, cx);
    }

    /// Reads a folder under development, then asks like for the others.
    pub fn look_in_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        let job = folder.display().to_string();
        let host = self.host.clone();
        let read = cx.background_spawn(async move {
            let package = Package::from_folder(&folder)?;
            let missing = host.missing_consent(&package);
            Ok::<_, HostError>(Candidate::Local { package: Box::new(package), folder, missing })
        });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |this, cx| match read {
                Ok(candidate) => {
                    this.jobs.remove(&job);
                    with_window(cx, move |window, cx| consent::open(job, candidate, window, cx));
                }
                Err(e) => this.finish(job, Some(Failure::Host(e)), cx),
            });
        })
        .detach();
    }

    pub fn accept_folder(&mut self, job: String, package: Package, folder: PathBuf, cx: &mut Context<Self>) {
        let host = self.host.clone();
        let consent: BTreeSet<_> = package.manifest.permissions.clone();
        self.jobs.insert(job.clone(), Job::Installing);
        let work = cx.background_spawn(async move { host.install(package, &consent, Origin::Folder(folder)) });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |this, cx| match done {
                Ok(info) => this.installed(job, &info, false, cx),
                Err(e) => this.finish(job, Some(Failure::Host(e)), cx),
            });
        })
        .detach();
        cx.notify();
    }

    /// Looks at the last release of each installed extension. `silently`: those
    /// that ask for nothing new are installed at once.
    pub fn look_for_updates(&mut self, silently: bool, cx: &mut Context<Self>) {
        let Some(fetcher) = self.fetcher(cx) else { return };
        for (id, pin) in self.host.list().iter().filter_map(|i| Some((i.manifest.id.clone(), pin(i)?))) {
            let (fetcher, version) = (fetcher.clone(), updates::current());
            let work = on_network(cx, async move { fetcher.check_plugin(&pin.repo, Some(&pin), None, &version).await });
            cx.spawn(async move |this, cx| {
                let found = match work.await {
                    Ok(Ok(found)) => found,
                    // The next check may do better; nothing is lost meanwhile.
                    Ok(Err(e)) => return tracing::info!("no update of {id}: {e}"),
                    Err(e) => return tracing::info!("no update of {id}: {e:#}"),
                };
                let _ = this.update(cx, |this, cx| {
                    let offer = match found {
                        PluginCheck::UpToDate => None,
                        PluginCheck::Update(release) if silently => {
                            return this.accept(id, release, Vec::new(), cx);
                        }
                        PluginCheck::Update(release) => {
                            Some(Offer::Version { release: Box::new(release), reasons: Vec::new() })
                        }
                        PluginCheck::NeedsConsent(release, reasons) => {
                            Some(Offer::Version { release: Box::new(release), reasons })
                        }
                        PluginCheck::NeedsApp(version) => Some(Offer::NeedsApp(version)),
                    };
                    match offer {
                        Some(offer) => _ = this.offers.insert(id, offer),
                        None => _ = this.offers.remove(&id),
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// Installs a version found earlier, after asking when it wants more.
    pub fn take_offer(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(Offer::Version { release, reasons }) = self.offers.get(id).cloned() else { return };
        if reasons.is_empty() {
            self.accept(id.to_owned(), *release, reasons, cx);
        } else {
            Self::ask(id.to_owned(), *release, reasons, false, cx);
        }
    }

    pub fn reload(&mut self, id: String, cx: &mut Context<Self>) {
        let host = self.host.clone();
        self.jobs.insert(id.clone(), Job::Installing);
        let work = cx.background_spawn({
            let id = id.clone();
            async move { host.reload(&id) }
        });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |this, cx| this.finish(id, done.err().map(Failure::Host), cx));
        })
        .detach();
        cx.notify();
    }

    pub fn uninstall(&mut self, id: String, cx: &mut Context<Self>) {
        self.offers.remove(&id);
        self.jobs.remove(&id);
        let host = self.host.clone();
        let work = cx.background_spawn({
            let id = id.clone();
            async move { host.uninstall(&id) }
        });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |this, cx| this.finish(id, done.err().map(Failure::Host), cx));
        })
        .detach();
    }
}
