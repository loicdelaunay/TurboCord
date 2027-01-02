//! Accounts and connections.

use super::{
    Core, Inner,
    call::{Order, Signal},
};
use crate::{
    Change, DeleteDecision, Error, InstanceConfig, InstanceId, Key, Notice, Result,
    devtools::Probe,
    disk::File,
    state::{Connection, Instance, Prepared},
};
use futures::StreamExt;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Weak},
    time::Instant,
};
use tokio::sync::mpsc;
use turbocord_client::{
    AppCommandIndex, CloseReason, Endpoints, Game, GatewayEvent, GatewayHandle, GatewayOptions, GuildSubscription,
    MemberRequest, MfaMethod, Password, PresenceUpdate, Rest, RestOptions, SettingsEdit, Status, Token, UserSettings,
    auth,
};
use turbocord_model::{Event, Snowflake};

/// The connection of one instance.
pub(super) struct Link {
    pub rest: Rest,
    pub gateway: GatewayHandle,
    /// The one the connection started with, or that the gateway gave.
    token: Token,
    /// Tells the events of this connection from those of a former one.
    number: u64,
    pub subscribed: HashSet<Snowflake>,
    /// Members asked for already: some left their guild and will never come.
    asked: HashSet<(Snowflake, Snowflake)>,
    /// Commands by guild or private conversation.
    pub commands: HashMap<Snowflake, Arc<AppCommandIndex>>,
    /// What was asked in this session: the sounds, and the statuses of the channels of some guilds.
    pub sounds_asked: bool,
    pub statuses_asked: HashSet<Snowflake>,
}

/// A login under way, on one server.
#[derive(Clone)]
pub struct LoginSession {
    core: Core,
    rest: Rest,
}

#[derive(Debug)]
pub enum LoginStep {
    /// Logged in, and connecting.
    Done(InstanceId),
    /// To give to [`LoginSession::verify`] with a code.
    MfaRequired(auth::MfaLogin),
}

#[derive(Debug)]
pub enum QrStep {
    /// An address to draw, renewed from time to time.
    Code(String),
    Scanned(auth::QrUser),
    Done(InstanceId),
    /// Refused on the phone.
    Cancelled,
    Expired,
}

impl LoginSession {
    pub fn endpoints(&self) -> &Endpoints {
        self.rest.endpoints()
    }

    pub async fn password(&self, login: &str, password: &str) -> Result<LoginStep> {
        let (session, login, password) = (self.clone(), login.to_owned(), Password::new(password));
        self.core
            .run(async move {
                match auth::login(&session.rest, &login, password.expose()).await? {
                    auth::Login::Token(token) => session.adopt(token).await.map(LoginStep::Done),
                    auth::Login::MfaRequired(pending) => Ok(LoginStep::MfaRequired(pending)),
                }
            })
            .await?
    }

    /// Returns the end of the phone number the code was sent to.
    pub async fn send_sms(&self, pending: auth::MfaLogin) -> Result<String> {
        let session = self.clone();
        Ok(self.core.run(async move { auth::send_sms(&session.rest, &pending).await }).await??)
    }

    pub async fn verify(&self, pending: auth::MfaLogin, method: MfaMethod, code: &str) -> Result<InstanceId> {
        let (session, code) = (self.clone(), code.to_owned());
        let work = async move { session.adopt(auth::verify(&session.rest, &pending, method, &code).await?).await };
        self.core.run(work).await?
    }

    /// Refused by official Discord, where accounts are created on its site.
    pub async fn register(&self, registration: auth::Registration) -> Result<InstanceId> {
        let session = self.clone();
        let work = async move { session.adopt(auth::register(&session.rest, &registration).await?).await };
        self.core.run(work).await?
    }

    /// With a token the user already has.
    pub async fn token(&self, token: &str) -> Result<InstanceId> {
        let (session, token) = (self.clone(), Token::new(token)?);
        self.core.run(async move { session.adopt(token).await }).await?
    }

    /// Login with a phone. Dropping the receiver gives up.
    pub fn qr(&self) -> mpsc::Receiver<Result<QrStep>> {
        let (steps, receiver) = mpsc::channel(4);
        let session = self.clone();
        self.core.0.rt.spawn(async move {
            let mut states = auth::qr(&session.rest);
            loop {
                let state = tokio::select! {
                    state = states.next() => state,
                    () = steps.closed() => return,
                };
                let Some(state) = state else { return };
                let step = match state {
                    Ok(auth::QrState::Code(url)) => Ok(QrStep::Code(url)),
                    Ok(auth::QrState::Scanned(user)) => Ok(QrStep::Scanned(user)),
                    Ok(auth::QrState::Token(token)) => session.adopt(token).await.map(QrStep::Done),
                    Ok(auth::QrState::Cancelled) => Ok(QrStep::Cancelled),
                    Ok(auth::QrState::Expired) => Ok(QrStep::Expired),
                    Err(e) => Err(e.into()),
                };
                if steps.send(step).await.is_err() {
                    return;
                }
            }
        });
        receiver
    }

    /// Adds the account of a token, or renews the token of an account known here.
    async fn adopt(&self, token: Token) -> Result<InstanceId> {
        let inner = &self.core.0;
        let endpoints = self.rest.endpoints().clone();
        let probe = Rest::new(endpoints.clone(), Some(token.clone()), RestOptions::default())?;
        let me = probe.me().await?;
        let config = {
            let mut state = inner.state.write();
            let known = state
                .instances
                .iter_mut()
                .find(|i| i.config.user_id == me.id && i.config.endpoints.api.origin() == endpoints.api.origin());
            match known {
                Some(instance) => {
                    // The API recognised the account, but says nothing of the gateway, which
                    // receives the token at every start: another one is not taken on the word
                    // of the address typed this time.
                    let saved = &instance.config.endpoints;
                    let gateway = endpoints.gateway.host();
                    if gateway == saved.gateway.host() || gateway == endpoints.api.host() {
                        instance.config.endpoints = endpoints;
                    }
                    instance.config.connect = true;
                    instance.config.username.clone_from(&me.username);
                    instance.config.clone()
                }
                None => {
                    let id = InstanceId(state.saved.next_instance);
                    state.saved.next_instance += 1;
                    let config = InstanceConfig {
                        id,
                        name: endpoints.name.clone(),
                        user_id: me.id,
                        username: me.username.clone(),
                        connect: true,
                        endpoints,
                    };
                    let mut instance = Instance::new(config.clone(), Connection::Connecting);
                    instance.me = me;
                    state.instances.push(instance);
                    config
                }
            }
        };
        let (secrets, name, copy) = (inner.secrets.clone(), config.secret_name(), token.clone());
        let _ = tokio::task::spawn_blocking(move || secrets.set(&name, &copy)).await;
        inner.check_secrets();
        inner.disk.changed(File::Config);
        inner.disk.changed(File::State);
        inner.changes.send([Change::Instances, Change::Guilds], []);
        let id = config.id;
        inner.link(config, token)?;
        Ok(id)
    }
}

impl Core {
    /// Finds how to talk to a server from its address.
    pub async fn discover(&self, address: &str) -> Result<Endpoints> {
        let address = address.to_owned();
        Ok(self.run(async move { Endpoints::discover(&address).await }).await??)
    }

    pub fn log_in(&self, endpoints: Endpoints) -> Result<LoginSession> {
        let options = RestOptions { locale: Some(self.0.locale()), inspector: None };
        Ok(LoginSession { core: self.clone(), rest: Rest::new(endpoints, None, options)? })
    }

    /// Connects an instance again, at once if it was waiting to do so.
    pub async fn reconnect(&self, instance: InstanceId) -> Result<()> {
        let inner = self.0.clone();
        {
            let mut state = inner.state.write();
            state.instance_mut(instance).ok_or(Error::UnknownInstance)?.config.connect = true;
        }
        inner.disk.changed(File::Config);
        if let Some(link) = inner.links.lock().get(&instance) {
            link.gateway.poke();
            return Ok(());
        }
        self.run(Inner::connect(inner, instance)).await
    }

    /// Goes offline until told otherwise, keeping the account.
    pub fn disconnect(&self, instance: InstanceId) {
        let inner = &self.0;
        // First: a connection waiting for the keyring looks at it before it starts.
        if let Some(instance) = inner.state.write().instance_mut(instance) {
            instance.config.connect = false;
        }
        inner.links.lock().remove(&instance);
        inner.order(Order::Gateway(instance, Signal::Closed));
        inner.disk.changed(File::Config);
        inner.update(|state, fx| state.set_connection(instance, Connection::Off, fx));
    }

    /// Ends the session on the server too. The instance stays in the list.
    pub async fn log_out(&self, instance: InstanceId) -> Result<()> {
        let inner = self.0.clone();
        let config = inner.state.read().instance(instance).ok_or(Error::UnknownInstance)?.config.clone();
        self.run(async move {
            let link = inner.links.lock().remove(&instance);
            inner.order(Order::Gateway(instance, Signal::Closed));
            if let Some(link) = link {
                // The token is forgotten here whatever the server says.
                if let Err(e) = auth::logout(&link.rest).await {
                    tracing::info!("the server did not end the session: {e}");
                }
            }
            inner.forget_token(&config).await;
            // One may have started meanwhile, with the token it had just read.
            inner.links.lock().remove(&instance);
            inner.update(|state, fx| state.set_connection(instance, Connection::LoggedOut, fx));
        })
        .await
    }

    /// Logs out and forgets everything about an instance.
    pub async fn remove_instance(&self, instance: InstanceId) -> Result<()> {
        self.log_out(instance).await?;
        let inner = &self.0;
        let mut changes = vec![Change::Instances, Change::Guilds, Change::PrivateChannels, Change::Tabs];
        {
            let mut state = inner.state.write();
            let places = state.places();
            state.remove_instance(instance);
            state.forget_panes();
            if state.follow_places(&places) {
                changes.extend(state.all_changes());
            }
        }
        // None starts for an instance that is not there, but one may have just before.
        inner.links.lock().remove(&instance);
        inner.unsent.lock().retain(|(channel, _), _| channel.instance != instance);
        inner.disk.changed(File::Config);
        inner.disk.changed(File::State);
        inner.changes.send(changes, []);
        inner.sync();
        Ok(())
    }

    pub fn rename_instance(&self, instance: InstanceId, name: &str) {
        if let Some(instance) = self.0.state.write().instance_mut(instance) {
            name.trim().clone_into(&mut instance.config.name);
        }
        self.0.disk.changed(File::Config);
        self.0.changes.send([Change::Instances], []);
    }

    /// Moves an instance in the guild rail.
    pub fn move_instance(&self, instance: InstanceId, to: usize) {
        let mut state = self.0.state.write();
        if let Some(from) = state.instances.iter().position(|i| i.id() == instance) {
            let moved = state.instances.remove(from);
            let to = to.min(state.instances.len());
            state.instances.insert(to, moved);
        }
        drop(state);
        self.0.disk.changed(File::Config);
        self.0.changes.send([Change::Instances, Change::Guilds], []);
    }

    /// To call when the network changed or the computer woke up.
    pub fn network_changed(&self) {
        self.0.mutes.notify_one();
        self.0.links.lock().values().for_each(|l| l.gateway.poke());
        self.0.live.lock().poke();
    }

    /// Sets the status of an account, here and on its other devices.
    pub async fn set_status(
        &self,
        instance: InstanceId,
        status: turbocord_model::Status,
        custom_status: Option<turbocord_client::CustomStatus>,
    ) -> Result<()> {
        if !self.0.links.lock().contains_key(&instance) {
            return Err(Error::LoggedOut);
        }
        if let Some(instance) = self.0.state.write().instance_mut(instance) {
            instance.account.status = Some(status);
            instance.account.custom_status.clone_from(&custom_status);
        }
        self.0.show_status(instance);
        // Not to be disturbed: it may be ringing.
        self.0.order(Order::Refresh);
        self.0.mutes.notify_one();
        self.0.changes.send([Change::Instances], []);
        let edit = SettingsEdit { status: Some(status), custom_status: Some(custom_status), ..Default::default() };
        self.request(instance, move |rest| async move { rest.edit_settings(&edit).await }).await
    }

    /// What is being played on this computer, told to every server where the account shows it.
    pub fn set_playing(&self, game: Option<Game>) {
        let accounts: Vec<_> = {
            let mut state = self.0.state.write();
            if state.playing == game {
                return;
            }
            state.playing = game;
            state.instances.iter().map(|i| i.id()).collect()
        };
        accounts.into_iter().for_each(|id| self.0.show_status(id));
        self.0.changes.send([Change::Instances], []);
    }

    /// The games that official Discord recognises, asked without any account.
    pub async fn detectable_games(&self) -> Result<Vec<turbocord_client::DetectableGame>> {
        let rest = Rest::new(Endpoints::discord(), None, RestOptions::default())?;
        Ok(self.run(async move { rest.detectable_games().await }).await??)
    }

    /// Looks for members by name, to complete a mention. They come as [`Change::Members`].
    pub fn search_members(&self, guild: Key, prefix: &str) {
        if let Some(link) = self.0.links.lock().get(&guild.instance) {
            link.gateway.request_members(MemberRequest::search(guild.id, prefix, 25));
        }
    }
}

impl Inner {
    /// Connects with the token of the keyring.
    pub(super) async fn connect(inner: Arc<Self>, id: InstanceId) {
        let Some(config) = inner.state.read().instance(id).map(|i| i.config.clone()) else { return };
        let (secrets, name) = (inner.secrets.clone(), config.secret_name());
        let token = tokio::task::spawn_blocking(move || secrets.get(&name)).await.ok().flatten();
        inner.check_secrets();
        // The keyring may have waited for the user, who may have changed their mind.
        if !inner.state.read().instance(id).is_some_and(|i| i.config.connect) {
            return;
        }
        let connected = token.is_some_and(|token| match inner.link(config, token) {
            Ok(()) => true,
            Err(e) => {
                tracing::error!("could not connect: {e}");
                false
            }
        });
        if !connected {
            inner.update(|state, fx| state.set_connection(id, Connection::LoggedOut, fx));
        }
    }

    /// Does nothing when the user went offline, or removed the account, meanwhile.
    fn link(self: &Arc<Self>, config: InstanceConfig, token: Token) -> Result<()> {
        static NUMBER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let number = NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let id = config.id;
        let inspector: Arc<dyn turbocord_client::Inspector> =
            Arc::new(Probe { tools: self.tools.clone(), instance: id });
        let options = RestOptions { locale: Some(self.locale()), inspector: Some(inspector.clone()) };
        let rest = Rest::new(config.endpoints.clone(), Some(token.clone()), options)?;
        let presence = self.presence(id);
        let options = GatewayOptions { presence, locale: Some(self.locale()), inspector: Some(inspector) };
        let mut links = self.links.lock();
        let wanted = self.update(|state, fx| {
            let wanted = state.instance(id).is_some_and(|i| i.config.connect);
            if wanted {
                state.set_connection(id, Connection::Connecting, fx);
            }
            wanted
        });
        if !wanted {
            return Ok(());
        }
        let (gateway, events) = GatewayHandle::spawn(&self.rt, &config.endpoints, token.clone(), options);
        let link = Link {
            rest,
            gateway,
            token,
            number,
            subscribed: HashSet::new(),
            asked: HashSet::new(),
            commands: HashMap::new(),
            sounds_asked: false,
            statuses_asked: HashSet::new(),
        };
        links.insert(id, link);
        drop(links);
        self.rt.spawn(listen(Arc::downgrade(self), id, number, events));
        Ok(())
    }

    async fn forget_token(&self, config: &InstanceConfig) {
        let (secrets, name) = (self.secrets.clone(), config.secret_name());
        let _ = tokio::task::spawn_blocking(move || secrets.delete(&name)).await;
        self.check_secrets();
    }

    /// Forgets a dead token, unless it was replaced and the server closed the
    /// connection of the former one first.
    async fn token_refused(inner: Arc<Self>, id: InstanceId, name: String, refused: Token) {
        let secrets = inner.secrets.clone();
        let replaced = tokio::task::spawn_blocking(move || secrets.delete_only(&name, &refused)).await;
        inner.check_secrets();
        if replaced.unwrap_or(false) {
            // At most once more: refused in its turn, it will be the one expected.
            return Self::connect(inner, id).await;
        }
        inner.changes.send([], [Notice::LoginExpired(id)]);
    }

    pub(super) async fn fetch_account(self: Arc<Self>, id: InstanceId) {
        let Ok(rest) = self.rest(id) else { return };
        let Some(before) = self.state.read().instance(id).map(|i| i.account.clone()) else { return };
        match rest.settings().await {
            Ok(mut settings) => {
                self.update(|state, fx| {
                    if let Some(instance) = state.instance_mut(id) {
                        // What the user chose while we were asking is more recent.
                        instance.account.changes_since(&before).apply(&mut settings);
                        instance.account = settings;
                        fx.changes.extend([Change::Guilds, Change::Instances]);
                    }
                });
                self.show_status(id);
            }
            // Only the status and the order of the guilds are missing.
            Err(e) => tracing::info!("no account settings: {e}"),
        }
    }

    /// Replaces the subscriptions of an instance by these.
    pub(super) fn subscribe(&self, id: InstanceId, wanted: HashMap<Snowflake, GuildSubscription>) {
        self.ask_statuses(id, wanted.keys().copied());
        let mut links = self.links.lock();
        let Some(link) = links.get_mut(&id) else { return };
        link.subscribed.retain(|guild| {
            let keep = wanted.contains_key(guild);
            if !keep {
                link.gateway.unsubscribe(*guild);
            }
            keep
        });
        for (guild, subscription) in wanted {
            link.subscribed.insert(guild);
            link.gateway.subscribe(guild, subscription);
        }
    }

    /// Asks who the authors of messages are in their guild: nickname and roles.
    pub(super) fn ask_members(&self, guild: Key, mut users: Vec<Snowflake>) {
        const MAX_ASKED: usize = 10_000;
        let mut links = self.links.lock();
        let Some(link) = links.get_mut(&guild.instance) else { return };
        if link.asked.len() > MAX_ASKED {
            link.asked.clear();
        }
        users.retain(|user| link.asked.insert((guild.id, *user)));
        if !users.is_empty() {
            link.gateway.request_members(MemberRequest::users(guild.id, users));
        }
    }

    fn receive(self: &Arc<Self>, id: InstanceId, event: GatewayEvent) {
        match event {
            GatewayEvent::Status(status) => self.status_changed(id, status),
            GatewayEvent::Event(event) => self.dispatched(id, event),
            GatewayEvent::TokenRotated(token) => {
                if let Some(link) = self.links.lock().get_mut(&id) {
                    link.rest.set_token(Some(token.clone()));
                    link.token = token.clone();
                }
                let Some(name) = self.state.read().instance(id).map(|i| i.config.secret_name()) else { return };
                let inner = self.clone();
                self.rt.spawn_blocking(move || {
                    inner.secrets.set(&name, &token);
                    inner.check_secrets();
                });
            }
        }
    }

    fn status_changed(self: &Arc<Self>, id: InstanceId, status: Status) {
        let resumed = status == Status::Online { resumed: true };
        let connection = match status {
            Status::Connecting => Connection::Connecting,
            Status::Online { .. } => Connection::Online,
            Status::Waiting { retry_in, failures, reason } => {
                Connection::Waiting { until: Instant::now() + retry_in, failures, reason }
            }
            Status::Closed(CloseReason::TokenRefused) => {
                let refused = self.links.lock().remove(&id).map(|link| link.token);
                let name = self.state.read().instance(id).map(|i| i.config.secret_name());
                if let Some((refused, name)) = refused.zip(name) {
                    self.rt.spawn(Self::token_refused(self.clone(), id, name, refused));
                }
                Connection::LoggedOut
            }
            Status::Closed(reason) => {
                self.links.lock().remove(&id);
                Connection::Refused(reason)
            }
        };
        self.update(|state, fx| state.set_connection(id, connection, fx));
        self.order(Order::Refresh);
        if let Status::Closed(_) = status {
            self.order(Order::Gateway(id, Signal::Closed));
        }
        if resumed {
            self.order(Order::Gateway(id, Signal::Resumed));
            // No `READY` will tell to load what was opened meanwhile.
            self.state.write().forget_failures(id);
            self.sync();
        }
    }

    fn dispatched(self: &Arc<Self>, id: InstanceId, event: Event) {
        self.hooks.on_event(id, &event);
        let signal = Signal::of(&event, self.state.read().instance(id).map(|i| i.me.id));
        // Whether it rings, here or there.
        let rings = match &event {
            Event::CallCreate(_) | Event::CallUpdate(_) | Event::CallDelete(_) => true,
            Event::VoiceStateUpdate(state) => state.guild_id.is_none(),
            Event::RelationshipAdd(_) | Event::UserSettingsUpdate(_) | Event::UserGuildSettingsUpdate(_) => true,
            Event::Ready(_) | Event::ChannelDelete(_) => true,
            _ => false,
        };
        match event {
            Event::Ready(ready) => {
                let sounds = self.links.lock().get_mut(&id).is_some_and(|link| {
                    link.statuses_asked.clear();
                    std::mem::take(&mut link.sounds_asked)
                });
                let official = self.state.read().instance(id).is_some_and(|i| i.config.endpoints.quirks.official);
                // The long part, done while the interface can still read.
                let ready = Prepared::new(*ready, official);
                self.update(|state, fx| state.apply_ready(id, ready, fx));
                self.read_again(id);
                self.show_status(id);
                self.disk.changed(File::Config);
                // They may have changed meanwhile.
                if sounds {
                    Core(self.clone()).load_sounds(id);
                }
            }
            Event::VoiceEffect(effect) => self.hear_effect(id, &effect),
            Event::MessageDelete(m) => self.deleted(Key::new(id, m.channel_id), &[m.id]),
            Event::MessageDeleteBulk(m) => self.deleted(Key::new(id, m.channel_id), &m.ids),
            Event::MessageUpdate(patch) => {
                let channel = Key::new(id, patch.channel_id);
                let known = self.state.read().known_message(channel, patch.id);
                let changed = |old: &str| patch.content.as_ref().is_some_and(|new| new != old);
                let keep = known.filter(|i| changed(&i.message.content)).is_some_and(|item| {
                    let mut after = item.message.clone();
                    (*patch).clone().apply(&mut after);
                    self.hooks.on_edited(&item.message, &after, channel);
                    self.hooks.on_edit(&item.message, channel) || self.state.read().remembers(channel, &item.message).1
                });
                self.update(|state, fx| state.edit_message(channel, *patch, keep, fx));
            }
            Event::MessageCreate(message) => {
                let remember = self.hooks.wants_recent_messages() || self.state.read().looks_back();
                self.update(|state, fx| state.message_received(id, *message, remember, fx));
            }
            Event::MessageAck(ack) if self.is_echo(id, &ack) => {}
            Event::MessageAck(ack) if ack.manual => {
                let channel = Key::new(id, ack.channel_id);
                // What was read here in the meantime no longer counts.
                self.acks.lock().forget(channel);
                self.update(|state, fx| state.unread_from(channel, ack.message_id, ack.mention_count, fx));
            }
            Event::CommandsChanged(changed) => {
                if let Some(link) = self.links.lock().get_mut(&id) {
                    link.commands.remove(&changed.guild_id);
                }
            }
            Event::UserSettingsUpdate(_) => {
                self.update(|state, fx| state.apply(id, event, fx));
                self.show_status(id);
            }
            event => self.update(|state, fx| state.apply(id, event, fx)),
        }
        // Once the state says it too.
        if let Some(signal) = signal.filter(|s| !s.is_for_a_call() || self.state.read().call.is_some()) {
            self.order(Order::Gateway(id, signal));
        }
        if rings {
            self.order(Order::Refresh);
        }
    }

    fn presence(&self, id: InstanceId) -> Option<PresenceUpdate> {
        let state = self.state.read();
        presence(&state.instance(id)?.account, state.playing.as_ref())
    }

    /// The status of the account, chosen here or on another device, is for this
    /// connection too.
    pub(super) fn show_status(&self, id: InstanceId) {
        let presence = self.presence(id);
        if let Some((link, presence)) = self.links.lock().get(&id).zip(presence) {
            link.gateway.set_presence(presence);
        }
    }

    /// Lets the hooks decide what becomes of deleted messages.
    pub(super) fn deleted(self: &Arc<Self>, channel: Key, ids: &[Snowflake]) {
        for id in ids {
            let known = self.state.read().known_message(channel, *id);
            // Plugins are told in any case.
            let decision = known.map_or(DeleteDecision::Remove, |i| {
                let asked = self.hooks.on_delete(&i.message, channel);
                if self.state.read().remembers(channel, &i.message).0 { DeleteDecision::Keep } else { asked }
            });
            self.update(|state, fx| state.delete_message(channel, *id, decision, fx));
        }
    }
}

/// `playing` is left out where the account hides it, and when it is invisible.
fn presence(account: &UserSettings, playing: Option<&Game>) -> Option<PresenceUpdate> {
    let status = account.status?;
    let shown = account.show_current_game != Some(false) && status != turbocord_model::Status::Invisible;
    let game = playing.filter(|_| shown).cloned();
    Some(PresenceUpdate { status, custom_status: account.custom_status.clone(), idle_since: None, game })
}

/// Applies what one connection receives, until it is replaced or closed.
async fn listen(inner: Weak<Inner>, id: InstanceId, number: u64, mut events: mpsc::Receiver<GatewayEvent>) {
    while let Some(event) = events.recv().await {
        let Some(inner) = inner.upgrade() else { return };
        if inner.links.lock().get(&id).is_none_or(|l| l.number != number) {
            return;
        }
        inner.receive(id, event);
    }
}

#[cfg(test)]
mod tests {
    use super::{Game, UserSettings, presence};
    use turbocord_model::Status;

    #[test]
    fn a_game_is_told_unless_it_is_hidden() {
        let game = Game { name: "Chess".into(), application: None, since: 0 };
        let told = |status: Option<Status>, shown: Option<bool>| {
            let account = UserSettings { status, show_current_game: shown, ..Default::default() };
            presence(&account, Some(&game)).map(|p| p.game.is_some())
        };
        assert_eq!(told(Some(Status::Dnd), None), Some(true));
        assert_eq!(told(Some(Status::Online), Some(true)), Some(true));
        assert_eq!(told(Some(Status::Online), Some(false)), Some(false));
        assert_eq!(told(Some(Status::Invisible), None), Some(false));
        // Until the status of the account is known, nothing takes its place.
        assert_eq!(told(None, None), None);
    }
}
