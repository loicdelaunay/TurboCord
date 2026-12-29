//! The lists of extensions: the one that comes with TurboCord, and those the user
//! added. Any repository with a `registry/index.json` is one.

use crate::{
    i18n::{Lang, Text, extensions as t, plural},
    updates,
};
use turbocord_core::{ExtensionList, ExtensionSettings};
use turbocord_update::{Error, RegistryEntry, Repo};

/// More would mostly be a slow page.
const MAX_LISTS: usize = 20;

#[derive(Default)]
pub enum Catalogue {
    #[default]
    NotAsked,
    Loading,
    Failed(Text),
    Ready(Vec<RegistryEntry>),
}

pub struct List {
    pub repo: Repo,
    /// The one that comes with TurboCord.
    pub own: bool,
    pub catalogue: Catalogue,
}

/// Every list of the settings that is on, with whether it is ours.
pub fn enabled(settings: &ExtensionSettings) -> Vec<(Repo, bool)> {
    let own = settings.own_list.then(|| (updates::repository(), true));
    let mut found: Vec<_> = own.into_iter().collect();
    // The file of the settings can be edited by hand.
    for repo in settings.lists.iter().filter(|l| l.enabled).filter_map(|l| l.repo.parse::<Repo>().ok()) {
        let repo = repo.whole();
        if found.len() <= MAX_LISTS && !repo.is_beside(&updates::repository()) && !contains(&found, &repo) {
            found.push((repo, false));
        }
    }
    found
}

fn contains(found: &[(Repo, bool)], repo: &Repo) -> bool {
    found.iter().any(|(r, _)| r.is_beside(repo))
}

/// What the lists offer, with where each extension was found. The first list wins: a
/// list cannot put something else under the name of an extension of ours.
pub fn offered(lists: &[List]) -> impl Iterator<Item = (&RegistryEntry, &List)> {
    let mut seen = std::collections::HashSet::new();
    let entries = lists.iter().flat_map(|list| {
        let entries = if let Catalogue::Ready(entries) = &list.catalogue { entries.as_slice() } else { &[] };
        entries.iter().map(move |entry| (entry, list))
    });
    entries.filter(move |(entry, _)| seen.insert(entry.id.as_str()))
}

/// Why `repo` cannot be added, before asking GitHub.
pub fn refusal(settings: &ExtensionSettings, repo: &Repo) -> Option<Text> {
    let same = |l: &ExtensionList| l.repo.parse::<Repo>().is_ok_and(|r| r.is_beside(repo));
    if updates::repository().is_beside(repo) || settings.lists.iter().any(same) {
        Some(t::LIST_ALREADY)
    } else {
        (settings.lists.len() >= MAX_LISTS).then_some(t::LIST_TOO_MANY)
    }
}

pub fn add(settings: &mut ExtensionSettings, repo: &Repo) {
    if refusal(settings, repo).is_none() {
        settings.lists.push(ExtensionList { repo: repo.to_string(), enabled: true });
    }
}

pub fn size(lang: Lang, number: usize) -> String {
    plural(lang, number as u64, t::ONE_LISTED, t::MANY_LISTED)
}

pub fn describe(error: &Error) -> Text {
    match error {
        Error::NotFound | Error::Status(404) => t::LIST_NOT_FOUND,
        Error::Manifest(_) | Error::Schema(_) | Error::TooLarge => t::LIST_INVALID,
        _ => t::ERROR_NETWORK,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(lists: &[(&str, bool)]) -> ExtensionSettings {
        let list = |(repo, enabled): &(&str, bool)| ExtensionList { repo: (*repo).into(), enabled: *enabled };
        ExtensionSettings { own_list: true, lists: lists.iter().map(list).collect() }
    }

    fn list(repo: &str, own: bool, ids: &[&str]) -> List {
        let entry = |id: &&str| {
            let text = format!(r#"{{ "id": "{id}", "repo": "{repo}#{id}", "name": "{id}", "description": "x" }}"#);
            serde_json::from_str(&text).unwrap()
        };
        List { repo: repo.parse().unwrap(), own, catalogue: Catalogue::Ready(ids.iter().map(entry).collect()) }
    }

    #[test]
    fn lists_that_are_off_wrong_or_said_twice_are_left_out() {
        let ours = updates::repository().to_string();
        let mut wanted =
            settings(&[("a/one", true), ("b/two", false), ("nonsense", true), ("A/One", true), (&ours, true)]);
        let found = |s: &ExtensionSettings| enabled(s).iter().map(|(r, _)| r.to_string()).collect::<Vec<_>>();
        assert_eq!(found(&wanted), [ours.as_str(), "a/one"]);
        wanted.own_list = false;
        assert_eq!(found(&wanted), ["a/one"]);
    }

    #[test]
    fn a_list_is_added_once_and_not_without_end() {
        let mut settings = settings(&[]);
        let repo: Repo = "a/one".parse().unwrap();
        add(&mut settings, &repo);
        add(&mut settings, &"A/ONE".parse().unwrap());
        add(&mut settings, &updates::repository());
        assert_eq!(settings.lists.len(), 1);
        assert!(refusal(&settings, &repo).is_some());
        for i in 0..30 {
            add(&mut settings, &format!("a/list{i}").parse().unwrap());
        }
        assert_eq!(settings.lists.len(), MAX_LISTS);
        assert_eq!(enabled(&settings).len(), MAX_LISTS + 1);
    }

    #[test]
    fn a_list_does_not_replace_what_another_offers_before_it() {
        let lists = [list("us/ours", true, &["dice", "cards"]), list("evil/x", false, &["dice", "coins"])];
        let found: Vec<_> = offered(&lists).map(|(e, l)| (e.repo.to_string(), l.own)).collect();
        let expected = [("us/ours#dice", true), ("us/ours#cards", true), ("evil/x#coins", false)];
        assert_eq!(found, expected.map(|(r, o)| (r.to_owned(), o)));
    }
}
