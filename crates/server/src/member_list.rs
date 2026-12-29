//! The sorted member list shown next to a channel. Clients subscribe to ranges
//! of it and get them whole again after a change.

use crate::{
    app::{App, Ctx},
    error::Result,
    gateway::session::{ListView, Packet, Session},
    guild::GuildState,
    store,
};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
    time::Duration,
};
use turbocord_model::{
    gateway::{MemberListEntry, MemberListGroup, MemberListItem, MemberListOp, MemberListUpdate},
    *,
};

/// Changes come in bursts, when many people connect for instance.
const DELAY: Duration = Duration::from_millis(500);
const MAX_RANGES: usize = 5;

enum Line {
    Group(usize),
    Member(Snowflake),
}

struct Layout {
    groups: Vec<MemberListGroup>,
    lines: Vec<Line>,
}

/// Online members under their highest hoisted role, then the other online
/// members, then everyone else.
fn layout(guild: &GuildState, channel: Snowflake, online: &HashMap<Snowflake, Presence>) -> Layout {
    let mut hoisted: Vec<_> = guild.roles.iter().filter(|r| r.hoist && r.id != guild.id).collect();
    hoisted.sort_by_key(|r| std::cmp::Reverse((r.position, std::cmp::Reverse(r.id))));
    let mut names: Vec<String> = hoisted.iter().map(|r| r.id.to_string()).collect();
    names.extend(["online".into(), "offline".into()]);

    let mut buckets: Vec<Vec<(&str, Snowflake)>> = vec![Vec::new(); names.len()];
    for (id, member) in &guild.members {
        if !guild.channel_permissions(*id, channel).contains(Permissions::VIEW_CHANNEL) {
            continue;
        }
        let bucket = if online.contains_key(id) {
            hoisted.iter().position(|r| member.roles.contains(&r.id)).unwrap_or(hoisted.len())
        } else {
            hoisted.len() + 1
        };
        buckets[bucket].push((&member.sort_name, *id));
    }
    let mut out = Layout { groups: Vec::new(), lines: Vec::new() };
    for (name, mut members) in names.into_iter().zip(buckets).filter(|(_, m)| !m.is_empty()) {
        members.sort_unstable();
        out.lines.push(Line::Group(out.groups.len()));
        out.lines.extend(members.iter().map(|(_, id)| Line::Member(*id)));
        out.groups.push(MemberListGroup { id: name, count: members.len() as u32 });
    }
    out
}

/// Keeps what a client asked for within reason.
pub fn view(channel: Snowflake, ranges: &[[u32; 2]]) -> ListView {
    let ranges =
        ranges.iter().take(MAX_RANGES).filter(|[a, b]| a <= b).map(|[a, b]| [*a, (*b).min(a.saturating_add(99))]);
    ListView { channel, ranges: ranges.collect(), sent: 0 }
}

/// Sends each session the ranges it watches, unless it already has them.
pub fn send(cx: &Ctx, guild: &GuildState, watchers: &[(Arc<Session>, Vec<ListView>)]) -> Result<()> {
    let online: HashMap<_, _> =
        cx.app.hub.presences(guild.members.keys().copied()).into_iter().filter_map(|p| Some((p.id()?, p))).collect();
    let mut layouts: HashMap<Snowflake, Layout> = HashMap::new();
    for (session, views) in watchers {
        for view in views {
            // Access may have been lost since the subscription.
            if !guild.channel_permissions(session.user, view.channel).contains(Permissions::VIEW_CHANNEL) {
                continue;
            }
            let layout = layouts.entry(view.channel).or_insert_with(|| layout(guild, view.channel, &online));
            let update = MemberListUpdate {
                guild_id: guild.id,
                id: guild.list_id(view.channel),
                member_count: guild.members.len() as u32,
                online_count: online.len() as u32,
                groups: layout.groups.clone(),
                ops: view.ranges.iter().map(|r| sync(cx, guild, layout, *r, &online)).collect::<Result<_>>()?,
            };
            let packet = Packet::new("GUILD_MEMBER_LIST_UPDATE", &update)?;
            let mut hash = DefaultHasher::new();
            packet.data.get().hash(&mut hash);
            if session.list_changed(guild.id, view.channel, hash.finish()) {
                session.push(&packet);
            }
        }
    }
    Ok(())
}

fn sync(
    cx: &Ctx,
    guild: &GuildState,
    layout: &Layout,
    range: [u32; 2],
    online: &HashMap<Snowflake, Presence>,
) -> Result<MemberListOp> {
    let mut items = Vec::new();
    for line in layout.lines.iter().skip(range[0] as usize).take((range[1] - range[0] + 1) as usize) {
        items.push(match line {
            Line::Group(i) => {
                let g = &layout.groups[*i];
                MemberListItem::Group { id: g.id.clone(), count: g.count }
            }
            Line::Member(id) => {
                let Some(member) = store::member(cx, guild.id, *id)? else { continue };
                let offline = || Presence { user: Some(PartialUser { id: *id }), ..Default::default() };
                let presence = Some(online.get(id).cloned().unwrap_or_else(offline));
                MemberListItem::Member(Box::new(MemberListEntry { member, presence }))
            }
        });
    }
    Ok(MemberListOp::Sync { range, items })
}

impl App {
    /// Recomputes the lists of `guild` shortly, if anyone is looking at them.
    pub fn refresh_lists(self: &Arc<Self>, guild: Snowflake) {
        if self.hub.watchers(guild).is_empty() || !self.stale_lists.lock().insert(guild) {
            return;
        }
        let app = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(DELAY).await;
            app.stale_lists.lock().remove(&guild);
            let sent = app.read(move |cx| send(cx, &*cx.guild(guild)?, &cx.app.hub.watchers(guild))).await;
            if let Err(e) = sent {
                tracing::debug!("member list of {guild} not refreshed: {e:?}");
            }
        });
    }

    /// To be called after any change of status, connection or disconnection.
    pub fn presence_changed(self: &Arc<Self>, user: Snowflake) {
        match self.hub.announce_presence(user) {
            Ok(guilds) => guilds.into_iter().for_each(|g| self.refresh_lists(g)),
            Err(e) => tracing::error!("presence not announced: {e:?}"),
        }
    }
}
