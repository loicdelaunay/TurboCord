//! What is displayed, and what has to be loaded for it.

use super::{Core, Inner};
use crate::{
    Change, Error, Key, Location, PaneId, RailEntry, RailSection, Result, State, Tabs, View,
    disk::File,
    state::{Connection, History, LoadFailure, PAGE},
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use turbocord_client::{ArchivedThreads, GuildSubscription, Page, SettingsEdit, ThreadList, ThreadQuery};
use turbocord_model::{ChannelKind, InstanceId, Message, Permissions, Snowflake};

/// Posts of a forum, or threads of a channel, found by the server.
#[derive(Clone, Debug, Default)]
pub struct Forum {
    /// Readable from the state from now on.
    pub posts: Vec<Key>,
    /// By post.
    pub first_messages: HashMap<Snowflake, Message>,
    pub has_more: bool,
    pub total: u32,
}

impl Core {
    // ---- Tabs ----

    /// Changes the tabs or their panes, then loads and subscribes to what became
    /// visible.
    pub fn tabs<R>(&self, f: impl FnOnce(&mut Tabs) -> R) -> R {
        let inner = &self.0;
        let result = {
            let mut state = inner.state.write();
            let before = state.tabs().clone();
            let places = state.places();
            let result = f(&mut state.saved.tabs);
            if *state.tabs() == before {
                return result;
            }
            if let Location::Channel(channel) = state.tabs().active().location
                && let Some(guild) = state.guild_of(channel)
            {
                state.remember_channel(guild, channel.id);
            }
            state.forget_panes();
            let moved = state.follow_places(&places);
            inner.changes.send(if moved { state.all_changes() } else { vec![Change::Tabs] }, []);
            result
        };
        inner.disk.changed(File::State);
        inner.sync();
        result
    }

    /// Goes somewhere in the current tab.
    pub fn go(&self, location: Location) {
        self.tabs(|tabs| tabs.navigate(location));
    }

    /// Shows a place: in the pane where it is on screen, else in the current tab.
    pub fn reveal(&self, location: Location) {
        let there = self.read(|s| s.laid_out().find(|p| p.active().location == location).map(|p| p.id));
        self.tabs(|tabs| match there {
            Some(pane) => tabs.focus(pane),
            None => tabs.navigate(location),
        });
    }

    /// What is on screen of a channel, or of a guild. To ask before leaving it: which
    /// channels were in a guild is forgotten with it.
    pub fn shown_of(&self, place: Key) -> Vec<Location> {
        self.read(|s| {
            let locations = s.tabs().panes().iter().map(|p| &p.active().location);
            locations.filter(|l| l.channel() == Some(place) || s.guild_at(l) == Some(place)).cloned().collect()
        })
    }

    /// Goes to the friends in every pane that shows one of these places.
    pub fn leave(&self, places: &[Location]) {
        self.tabs(|tabs| tabs.leave(|l| places.contains(l)));
    }

    /// Goes to a guild, to the channel we were in.
    pub fn go_to_guild(&self, guild: Key) {
        let location = self.read(|state| state.entrance(guild));
        self.go(location);
    }

    /// Goes to a channel that may not be known yet, such as an archived thread. In
    /// the pane that is active now, whichever is when the server answers.
    pub async fn go_to_channel(&self, channel: Key) -> Result<()> {
        let pane = self.read(|state| state.tabs().active_pane().id);
        self.go_to_channel_in(pane, channel).await
    }

    async fn go_to_channel_in(&self, pane: PaneId, channel: Key) -> Result<()> {
        if self.read(|state| state.channel(channel).is_none()) {
            let inner = self.0.clone();
            self.run(async move { inner.fetch_channel(channel).await }).await??;
        }
        self.tabs(|tabs| tabs.navigate_in(pane, Location::Channel(channel)));
        Ok(())
    }

    /// Goes to a message in a pane, loading what surrounds it.
    pub async fn go_to_message(&self, pane: PaneId, channel: Key, message: Snowflake) -> Result<()> {
        self.go_to_channel_in(pane, channel).await?;
        let loaded = {
            let mut state = self.0.state.write();
            let window = state.instance_mut(channel.instance).and_then(|i| i.window_mut(channel.id));
            window.is_some_and(|w| {
                let found = w.index_of(message).is_some();
                if found {
                    w.target = Some(message);
                }
                found
            })
        };
        if loaded {
            self.0.changes.send([Change::Messages(channel)], []);
        } else {
            self.0.load(channel, Page::Around(message));
        }
        Ok(())
    }

    /// Tells what the window shows. Cheap when nothing changed.
    pub fn view(&self, f: impl FnOnce(&mut View)) {
        let inner = &self.0;
        {
            let mut state = inner.state.write();
            let before = state.view.clone();
            let places = state.places();
            f(&mut state.view);
            if state.view == before {
                return;
            }
            // Panes came back, or others took their place, when the window was resized.
            let moved = state.view.alone != before.alone && state.follow_places(&places);
            if moved || state.view.visible && !before.visible {
                inner.changes.send(state.all_changes(), []);
            }
        }
        inner.sync();
    }

    /// Receives who is typing in every guild, for a plugin that shows it.
    pub fn set_typing_everywhere(&self, wanted: bool) {
        let before = std::mem::replace(&mut self.0.state.write().typing_everywhere, wanted);
        if before != wanted {
            self.0.sync();
        }
    }

    // ---- History ----

    pub fn load_older(&self, channel: Key) {
        let oldest = self.read(|s| s.messages(channel).and_then(|w| w.oldest()));
        if let Some(oldest) = oldest {
            self.0.load(channel, Page::Before(oldest));
        }
    }

    pub fn load_newer(&self, channel: Key) {
        let newest = self.read(|s| s.messages(channel).and_then(|w| w.newest()));
        if let Some(newest) = newest {
            self.0.load(channel, Page::After(newest));
        }
    }

    /// Back to the present.
    pub fn load_latest(&self, channel: Key) {
        self.0.load(channel, Page::Latest);
    }

    /// Asks again for the page that could not be loaded.
    pub fn retry_load(&self, channel: Key) {
        let page = self.read(|s| s.messages(channel).map_or(Page::Latest, |w| w.to_retry()));
        self.0.load(channel, page);
    }

    /// Searches the posts of a forum or the threads of a channel.
    pub async fn load_posts(&self, channel: Key, query: ThreadQuery) -> Result<Forum> {
        let found =
            self.request(channel.instance, move |rest| async move { rest.search_threads(channel.id, &query).await });
        let found = found.await?;
        Ok(self.0.learn_threads(channel, found))
    }

    /// Archived threads of a channel. `before` is the archive date of the last
    /// one known, or its identifier for [`ArchivedThreads::JoinedPrivate`].
    pub async fn load_archived(&self, channel: Key, which: ArchivedThreads, before: Option<String>) -> Result<Forum> {
        let found = self.request(channel.instance, move |rest| async move {
            rest.archived_threads(channel.id, which, before.as_deref()).await
        });
        let found = found.await?;
        Ok(self.0.learn_threads(channel, found))
    }

    // ---- Reading ----

    pub fn mark_read(&self, channel: Key) {
        let read = self.0.update(|state, fx| {
            if let Some(window) = state.instance_mut(channel.instance).and_then(|i| i.window_mut(channel.id)) {
                window.divider = None;
            }
            state.read(channel, fx)
        });
        self.0.looked_at(&[channel]);
        if let Some(message) = read {
            self.0.queue_ack(channel, message);
        }
    }

    /// Marks every channel of a guild read, or every private conversation.
    pub fn mark_all_read(&self, instance: InstanceId, guild: Option<Snowflake>) {
        let channels: Vec<_> = self.read(|state| {
            let Some(instance) = state.instance(instance) else { return Vec::new() };
            let ids: Vec<_> = match guild.map(|g| instance.guilds.get(&g)) {
                Some(guild) => guild.into_iter().flat_map(|g| g.channels.keys().chain(g.threads.keys())).collect(),
                None => instance.private_channels.keys().collect(),
            };
            let unread = |id: &&Snowflake| instance.channel_badge(**id) != Default::default();
            ids.into_iter().filter(unread).map(|id| instance.key(*id)).collect()
        });
        for channel in channels {
            self.mark_read(channel);
        }
    }

    /// Marks a channel unread from `message` on.
    pub async fn mark_unread(&self, channel: Key, message: Snowflake) -> Result<()> {
        // What precedes is read, whether such a message exists or not.
        let last_read = Snowflake(message.0.saturating_sub(1));
        let mentions = self.0.update(|state, fx| {
            let mentions = state.mentions_since(channel, message);
            state.unread_from(channel, last_read, Some(mentions), fx);
            mentions
        });
        self.0.acks.lock().went_back(channel, last_read);
        self.request(
            channel.instance,
            move |rest| async move { rest.mark_unread(channel.id, last_read, mentions).await },
        )
        .await
    }

    // ---- Sidebar ----

    pub fn set_collapsed(&self, category: Key, collapsed: bool) {
        let guild = {
            let mut state = self.0.state.write();
            let set = &mut state.saved.collapsed;
            if collapsed {
                _ = set.insert(category)
            } else {
                _ = set.remove(&category)
            }
            state.guild_of(category)
        };
        self.0.disk.changed(File::State);
        self.0.changes.send(guild.map(Change::Channels), []);
    }

    pub fn set_hide_muted(&self, guild: Key, hide: bool) {
        let set = &mut self.0.state.write().saved.hide_muted;
        if hide {
            _ = set.insert(guild)
        } else {
            _ = set.remove(&guild)
        }
        self.0.disk.changed(File::State);
        self.0.changes.send([Change::Channels(guild)], []);
    }

    /// Changes the order and the folders of an instance's guilds. The account
    /// remembers it, except on official Discord: there it stays on this computer,
    /// and the order of the account no longer applies here.
    pub fn edit_rail(&self, instance: InstanceId, f: impl FnOnce(&mut Vec<RailEntry>)) {
        let mut state = self.0.state.write();
        let Some(mut entries) = state.instance(instance).map(|i| state.rail_entries(i)) else { return };
        let before = entries.clone();
        f(&mut entries);
        // Opening a folder is not reordering.
        let order = |entries: &[RailEntry]| {
            let mut entries = entries.to_vec();
            for entry in &mut entries {
                if let RailEntry::Folder(folder) = entry {
                    folder.open = false;
                }
            }
            entries
        };
        let moved = order(&before) != order(&entries);
        let rail = &mut state.saved.rail;
        match rail.iter_mut().find(|r| r.instance == instance) {
            Some(section) => {
                section.custom |= moved;
                section.entries = entries;
            }
            None => rail.push(RailSection { instance, custom: moved, entries }),
        }
        let official = state.instance(instance).is_some_and(|i| i.config.endpoints.quirks.official);
        drop(state);
        self.0.disk.changed(File::State);
        self.0.changes.send([Change::Guilds], []);
        if moved && !official {
            let inner = self.0.clone();
            self.0.rt.spawn(async move { inner.send_rail(instance).await });
        }
    }

    pub fn set_draft(&self, channel: Key, text: impl Into<String>) {
        self.0.state.write().set_draft(channel, text.into());
        self.0.disk.changed(File::State);
    }
}

/// What each pane shows.
pub(super) type Places = HashMap<PaneId, Location>;

impl State {
    pub(super) fn places(&self) -> Places {
        self.laid_out().map(|p| (p.id, p.active().location.clone())).collect()
    }

    /// Compares what panes show with what they did. Tells whether anything came on
    /// screen.
    pub(super) fn follow_places(&mut self, before: &Places) -> bool {
        let after = self.places();
        let came: Vec<_> =
            after.iter().filter(|(id, place)| before.get(id) != Some(place)).map(|(id, _)| *id).collect();
        came.iter().for_each(|pane| self.moved(*pane));
        for channel in before.values().filter_map(Location::channel) {
            if !after.values().any(|l| l.channel() == Some(channel)) {
                self.leave(channel);
            }
        }
        !came.is_empty()
    }

    /// The "new messages" line has been seen, and a failed load may be tried again.
    fn leave(&mut self, channel: Key) {
        if let Some(instance) = self.instance_mut(channel.instance) {
            let unread = instance.is_unread(channel.id);
            if let Some(window) = instance.window_mut(channel.id) {
                window.failure = None;
                window.target = None;
                window.divider = window.divider.filter(|_| unread);
            }
        }
    }

    /// What to receive from each guild, given what is displayed.
    fn subscriptions(&mut self, instance: InstanceId) -> HashMap<Snowflake, GuildSubscription> {
        let (visible, everywhere) = (self.view.visible, self.typing_everywhere);
        // Only those of the active pane are listed.
        let ranges = self.view.members.filter(|_| visible && self.settings.show_member_list);
        let active = self.tabs().active().location.clone();
        let channel = active.channel().filter(|c| c.instance == instance);
        let guild = self.guild_at(&active);
        let shown: HashSet<_> = self.laid_out().filter_map(|p| self.guild_at(&p.active().location)).collect();
        let Some(state) = self.instance_mut(instance) else { return HashMap::new() };
        let mut wanted = HashMap::new();
        if everywhere {
            let typing = GuildSubscription { typing: true, ..Default::default() };
            wanted.extend(state.guilds.keys().map(|id| (*id, typing.clone())));
        }
        // A thread shows the members of its channel.
        let list = channel.and_then(|c| {
            let info = state.channel(c.id)?;
            if info.kind.is_thread() { info.parent_id } else { Some(info.id) }
        });
        for (id, other) in &mut state.guilds {
            if ranges.is_none() || guild != Some(Key::new(instance, *id)) {
                // It is no longer kept up to date.
                other.member_list = None;
            }
        }
        for shown in shown.into_iter().filter(|g| g.instance == instance && state.guilds.contains_key(&g.id)) {
            let list = list.zip(ranges).filter(|_| guild == Some(shown));
            let channels = list.map(|(c, [first, last])| (c, crate::state::ranges(first, last)));
            let own = GuildSubscription {
                typing: visible || everywhere,
                threads: true,
                activities: visible,
                channels: channels.into_iter().collect(),
                ..Default::default()
            };
            wanted.insert(shown.id, own);
        }
        wanted
    }
}

impl Inner {
    /// Brings subscriptions, windows and read states in line with what is displayed.
    pub(super) fn sync(self: &Arc<Self>) {
        let (load, attended, read, unknown, subscriptions, talking) = self.update(|state, fx| {
            let (mut load, mut attended, mut read, mut unknown) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            for channel in state.shown_channels() {
                let instance = state.instance(channel.instance);
                let online = instance.is_some_and(|i| i.connection == Connection::Online);
                if instance.is_some_and(|i| i.channel(channel.id).is_some()) {
                    // Found: it may disappear, then be looked for again.
                    state.sought.remove(&channel);
                } else if online && instance.is_some_and(|i| i.ready) && !state.sought.contains_key(&channel) {
                    state.sought.insert(channel, false);
                    unknown.push(channel);
                }
                if state.open_window(channel) && online {
                    load.push(channel);
                }
                if state.is_attended(channel) {
                    attended.push(channel);
                    read.extend(state.read(channel, fx).map(|message| (channel, message)));
                }
            }
            let titles: Vec<_> = state
                .tabs()
                .all()
                .filter_map(|t| Some((t.id, state.channel_name(t.location.channel()?))))
                .filter(|(_, name)| !name.is_empty())
                .collect();
            for (tab, name) in titles {
                if state.saved.tabs.set_title(tab, name) {
                    fx.changes.insert(Change::Tabs);
                    self.disk.changed(File::State);
                }
            }
            let ids: Vec<_> = state.instances.iter().map(|i| i.id()).collect();
            let subscriptions: Vec<_> = ids.into_iter().map(|id| (id, state.subscriptions(id))).collect();
            let talking = state.shown_guild().and_then(|key| Some((key, state.strangers_in_voice(key)?)));
            (load, attended, read, unknown, subscriptions, talking)
        });
        for (instance, wanted) in subscriptions {
            self.subscribe(instance, wanted);
        }
        if let Some((guild, strangers)) = talking {
            self.ask_members(guild, strangers);
        }
        for channel in load {
            self.load(channel, Page::Latest);
        }
        self.looked_at(&attended);
        for (channel, message) in read {
            self.queue_ack(channel, message);
        }
        for channel in unknown {
            let inner = self.clone();
            self.rt.spawn(async move {
                let found = inner.fetch_channel(channel).await.is_ok();
                inner.update(|state, fx| {
                    if !found {
                        state.sought.insert(channel, true);
                    }
                    fx.changes.extend(state.all_changes());
                });
                if found {
                    inner.sync();
                }
            });
        }
    }

    pub(super) fn load(self: &Arc<Self>, channel: Key, page: Page) {
        let Ok(rest) = self.rest(channel.instance) else { return };
        let started = self.update(|state, fx| {
            let allowed = state.permissions(channel).contains(Permissions::READ_MESSAGE_HISTORY);
            let epoch = state.instance_mut(channel.instance)?.window_mut(channel.id)?.begin(page)?;
            if state.shows(channel) {
                fx.changes.insert(Change::Messages(channel));
            }
            Some((epoch, allowed))
        });
        let Some((epoch, allowed)) = started else { return };
        let inner = Arc::downgrade(self);
        self.rt.spawn(async move {
            let answer = if allowed {
                rest.messages(channel.id, page, PAGE as u8).await.map(History::Page).map_err(|e| LoadFailure::from(&e))
            } else {
                Ok(History::Hidden)
            };
            let Some(inner) = inner.upgrade() else { return };
            let authors: HashSet<_> = match &answer {
                Ok(History::Page(messages)) => {
                    messages.iter().filter(|m| m.webhook_id.is_none()).map(|m| m.author.id).collect()
                }
                _ => HashSet::new(),
            };
            let failed = answer.is_err();
            let missing = inner.update(|state, fx| state.history_received(channel, epoch, page, answer, fx));
            inner.deleted(channel, &missing);
            let unknown = {
                let state = inner.state.read();
                state.guild_of(channel).and_then(|key| Some((key, state.guild(key)?))).map(|(key, guild)| {
                    (key, authors.into_iter().filter(|id| !guild.members.contains_key(id)).collect::<Vec<_>>())
                })
            };
            if let Some((guild, unknown)) = unknown {
                inner.ask_members(guild, unknown);
            }
            // Back in the present with the end on screen: this is read.
            if !failed {
                inner.sync();
            }
        });
    }

    /// Hands the order of the guilds over to the account, again if it changed
    /// meanwhile. Without an answer it stays on this computer.
    async fn send_rail(self: Arc<Self>, instance: InstanceId) {
        let Ok(rest) = self.rest(instance) else { return };
        let folders = |state: &State| state.instance(instance).map(|i| state.folders(i));
        loop {
            let current = folders(&self.state.read());
            let Some(sent) = current else { return };
            let edit = SettingsEdit { guild_folders: Some(sent.clone()), ..Default::default() };
            if let Err(e) = rest.edit_settings(&edit).await {
                return tracing::info!("the order of the guilds was not saved: {e}");
            }
            let mut state = self.state.write();
            if folders(&state).as_ref() != Some(&sent) {
                continue;
            }
            if let Some(instance) = state.instance_mut(instance) {
                instance.account.guild_folders = sent;
            }
            if let Some(section) = state.saved.rail.iter_mut().find(|r| r.instance == instance) {
                section.custom = false;
            }
            drop(state);
            return self.disk.changed(File::State);
        }
    }

    pub(super) async fn fetch_channel(self: &Arc<Self>, channel: Key) -> Result<()> {
        let found = self.rest(channel.instance)?.channel(channel.id).await?;
        self.update(|state, fx| {
            let thread = found.kind.is_thread();
            if thread {
                state.learn_thread(channel.instance, found);
            } else {
                state.apply(channel.instance, turbocord_model::Event::ChannelUpdate(Box::new(found)), fx);
            }
            state.channel(channel).map(|_| ()).ok_or(Error::NotFound)
        })
    }

    fn learn_threads(self: &Arc<Self>, channel: Key, found: ThreadList) -> Forum {
        let forum = Forum {
            posts: found.threads.iter().map(|t| channel.with(t.id)).collect(),
            // The first message of a post has the identifier of the post.
            first_messages: found.first_messages.into_iter().map(|m| (m.channel_id, m)).collect(),
            has_more: found.has_more,
            total: found.total_results,
        };
        let mut state = self.state.write();
        let joined: HashSet<_> = found.members.iter().filter_map(|m| m.id).collect();
        for thread in found.threads {
            let (id, guild) = (thread.id, thread.guild_id);
            state.learn_thread(channel.instance, thread);
            let instance = state.instance_mut(channel.instance).filter(|_| joined.contains(&id));
            if let Some(guild) = instance.and_then(|i| i.guilds.get_mut(&guild?)) {
                guild.followed.insert(id);
            }
        }
        forum
    }
}

impl State {
    /// Adds a thread that was looked for, archived or not.
    pub(super) fn learn_thread(&mut self, instance: InstanceId, thread: turbocord_model::Channel) {
        let Some(instance) = self.instance_mut(instance) else { return };
        debug_assert!(!matches!(thread.kind, ChannelKind::Category));
        let home = thread.guild_id.or_else(|| instance.homes.get(&thread.parent_id?).copied());
        let Some(guild) = home.and_then(|g| instance.guilds.get_mut(&g)) else { return };
        instance.homes.insert(thread.id, guild.info.id);
        guild.threads.insert(thread.id, turbocord_model::Channel { guild_id: Some(guild.info.id), ..thread });
    }
}
