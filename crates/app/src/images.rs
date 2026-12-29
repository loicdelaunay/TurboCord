//! Where pictures come from. Only the hosts of an instance are asked: a picture
//! elsewhere would tell a stranger that its message was read.

use turbocord_core::{Key, Snowflake, State, state::Instance};
use turbocord_model::{Attachment, Channel, EmbedMedia, Emoji, Guild, Member, Sticker, StickerFormat, User};
use turbocord_ui::{avatar::RoleBadge, media::Source};

/// Most screens have at least that many pixels per point; servers only know a few sizes.
const SCALE: f32 = 2.0;

fn pixels(side: f32) -> u32 {
    (side * SCALE) as u32
}

/// `None` leaves the initials: only official Discord draws default avatars.
pub fn avatar(instance: &Instance, user: &User, side: f32) -> Option<Source> {
    own_avatar(instance, user, pixels(side), false).map(Source::from)
}

fn own_avatar(instance: &Instance, user: &User, size: u32, animate: bool) -> Option<String> {
    let known = user.avatar.is_some() || instance.config.endpoints.quirks.official;
    known.then(|| instance.config.endpoints.cdn().avatar(user, size, animate))
}

/// The avatar someone has in a guild.
pub fn member_avatar(instance: &Instance, guild: Option<Snowflake>, user: &User, side: f32) -> Option<Source> {
    avatar_in(instance, guild, user, pixels(side), false).map(Source::from)
}

/// The same as large as servers have it, and moving, to look at it alone.
pub fn whole_avatar(instance: &Instance, guild: Option<Snowflake>, user: &User) -> Option<String> {
    avatar_in(instance, guild, user, 1024, true)
}

fn avatar_in(instance: &Instance, guild: Option<Snowflake>, user: &User, size: u32, animate: bool) -> Option<String> {
    let member = guild.and_then(|g| instance.guilds.get(&g)?.members.get(&user.id));
    let own = member.filter(|m| m.avatar.is_some()).and_then(|m| {
        // The core files members under their identifier, without repeating it.
        let known = Member { user_id: Some(user.id), avatar: m.avatar.clone(), ..Default::default() };
        instance.config.endpoints.cdn().member_avatar(guild?, &known, size, animate)
    });
    own.or_else(|| own_avatar(instance, user, size, animate))
}

pub fn guild_icon(instance: &Instance, guild: &Guild, side: f32) -> Option<Source> {
    instance.config.endpoints.cdn().guild_icon(guild, pixels(side), false).map(Source::from)
}

/// The picture of a role. One made of an emoji has none.
pub fn role_icon(instance: &Instance, role: &turbocord_model::Role, side: f32) -> Option<Source> {
    instance.config.endpoints.cdn().role_icon(role, pixels(side)).map(Source::from)
}

/// What shows next to a name: the icon of the highest role that has one.
pub fn role_badge(state: &State, place: Key, user: Snowflake) -> Option<RoleBadge> {
    let instance = state.instance(place.instance)?;
    let guild = instance.guild_of(place.id)?;
    let member = guild.members.get(&user)?;
    let own = guild.info.roles.iter().filter(|r| member.roles.contains(&r.id));
    let role = own.filter(|r| r.icon.is_some() || r.unicode_emoji.is_some()).max_by_key(|r| r.position)?;
    let emoji = || role.unicode_emoji.clone().map(|e| Source::Emoji(e.into()));
    Some(RoleBadge { icon: role_icon(instance, role, 20.0).or_else(emoji)?, name: role.name.clone().into() })
}

/// Of a private conversation: the other person, or the icon of the group.
pub fn conversation(instance: &Instance, channel: &Channel, side: f32) -> Option<Source> {
    match instance.recipients(channel).next().filter(|_| channel.kind == turbocord_model::ChannelKind::Dm) {
        Some(user) => avatar(instance, user, side),
        None => instance.config.endpoints.cdn().channel_icon(channel, pixels(side)).map(Source::from),
    }
}

pub fn emoji(state: &State, instance: turbocord_core::InstanceId, id: Snowflake, animated: bool, side: f32) -> Source {
    let emoji = Emoji { id: Some(id), animated, ..Emoji::default() };
    let address = state.instance(instance).and_then(|i| i.config.endpoints.cdn().emoji(&emoji, pixels(side), true));
    address.unwrap_or_default().into()
}

/// `None` for Lottie animations, which cannot be drawn.
pub fn sticker(instance: &Instance, sticker: &Sticker) -> Option<Source> {
    let drawable = sticker.format_type != StickerFormat::Lottie;
    drawable.then(|| instance.config.endpoints.cdn().sticker(sticker).into())
}

pub fn attachment(instance: &Instance, file: &Attachment, width: f32, height: f32) -> Source {
    instance.config.endpoints.cdn().attachment(file, pixels(width), pixels(height)).into()
}

/// The copy the server made of a picture found elsewhere, or a picture of its own.
pub fn embed(instance: &Instance, media: &EmbedMedia) -> Option<Source> {
    let own = |url: &&String| {
        let endpoints = &instance.config.endpoints;
        let bases = [endpoints.cdn.as_str(), "https://media.discordapp.net/", "https://images-ext-"];
        let allowed = if endpoints.quirks.official { &bases[..] } else { &bases[..1] };
        allowed.iter().any(|base| url.starts_with(base))
    };
    let copy = media.proxy_url.as_ref().filter(|u| !u.is_empty());
    copy.or(media.url.as_ref().filter(own)).map(|u| u.clone().into())
}
