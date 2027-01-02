//! What people show with their name, from what the server says to what is drawn.

use crate::i18n::{Lang, people as t};
use turbocord_core::{
    Key, Snowflake, State,
    state::{GuildTag as Known, Instance},
};
use turbocord_model::{Reaction, RoleColors, User};
use turbocord_ui::{
    flair::{Burst, Decoration, Flair, Gradient, GuildTag, Nameplate, hex},
    media::Source,
};

/// Where it is drawn: lists hold many people.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    /// A message, or a profile.
    Alone,
    /// A line among others.
    List,
}

pub fn gradient(colors: RoleColors) -> Option<Gradient> {
    let RoleColors { primary_color, secondary_color, tertiary_color } = colors;
    let second = secondary_color?;
    Some(match tertiary_color {
        Some(third) => Gradient::three(primary_color, second, third),
        None => Gradient::two(primary_color, second),
    })
}

pub fn tag(instance: &Instance, known: Known, lang: Lang) -> GuildTag {
    let cdn = instance.config.endpoints.cdn();
    GuildTag {
        badge: known.badge.as_ref().map(|badge| cdn.tag_badge(known.guild.id, badge, 24).into()),
        label: match &known.name {
            Some(name) => t::tag_of(lang, name),
            None => t::TAG_OF_ANOTHER.get(lang).to_owned(),
        }
        .into(),
        tag: known.tag.into(),
    }
}

/// Around an avatar of that side. Nothing when the user does not want any.
pub fn decoration(
    state: &State,
    instance: &Instance,
    guild: Option<Snowflake>,
    user: &User,
    side: f32,
    place: Place,
) -> Option<Decoration> {
    if !state.settings.features.decorations {
        return None;
    }
    let chosen = instance.avatar_decoration(guild, user)?;
    let cdn = instance.config.endpoints.cdn();
    // The picture is larger than the avatar, and most screens have two pixels for one.
    let side = (side * 2.4) as u32;
    let picture = |animate| Source::from(cdn.avatar_decoration(chosen, side, animate));
    Some(Decoration {
        still: picture(false),
        moving: chosen.asset.starts_with("a_").then(|| picture(true)),
        quiet: place == Place::List,
    })
}

/// A colour for each name of the protocol. Ours: theirs are not documented.
fn palette(name: &str) -> u32 {
    match name {
        "crimson" => 0xb3263e,
        "berry" => 0x9a2d7a,
        "sky" => 0x3f9bd8,
        "teal" => 0x1f8f8a,
        "forest" => 0x2f7d3f,
        "bubble_gum" => 0xe06ba8,
        "violet" => 0x7a4fd0,
        "cobalt" => 0x2f55c8,
        "clover" => 0x5ca832,
        "lemon" => 0xd9b82a,
        "white" => 0xe6e6ee,
        _ => 0x808090,
    }
}

fn nameplate(state: &State, instance: &Instance, guild: Option<Snowflake>, user: &User) -> Option<Nameplate> {
    let chosen = state.settings.features.decorations.then(|| instance.nameplate(guild, user)).flatten()?;
    Some(Nameplate {
        image: instance.config.endpoints.cdn().nameplate(chosen).map(Source::from),
        rgb: palette(&chosen.palette),
    })
}

/// Everything about someone seen from `place`, a channel or a guild.
pub fn of(state: &State, place: Key, user: &User, side: f32, at: Place, lang: Lang) -> Flair {
    let Some(instance) = state.instance(place.instance) else { return Flair::default() };
    let guild = state.guild_of(place).unwrap_or(place);
    let guild = instance.guilds.contains_key(&guild.id).then_some(guild.id);
    Flair {
        gradient: state.name_gradient(place, user.id).and_then(gradient),
        tag: instance.guild_tag(user).map(|known| tag(instance, known, lang)),
        decoration: decoration(state, instance, guild, user, side, at),
        nameplate: (at == Place::List).then(|| nameplate(state, instance, guild, user)).flatten(),
    }
}

/// The colours of a super reaction.
pub fn burst(reaction: &Reaction) -> Burst {
    Burst { colors: reaction.burst_colors.iter().filter_map(|c| hex(c)).take(8).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_role_gives_two_or_three_colours() {
        let two = RoleColors { primary_color: 1, secondary_color: Some(2), tertiary_color: None };
        assert_eq!(gradient(two), Some(Gradient::two(1, 2)));
        assert_eq!(gradient(RoleColors { secondary_color: None, ..two }), None);
        let three = RoleColors { tertiary_color: Some(3), ..two };
        assert_eq!(gradient(three), Some(Gradient::three(1, 2, 3)));
    }

    #[test]
    fn odd_colours_of_a_super_reaction_are_left_out() {
        let colors = ["#f0ca59", "red", ""].map(str::to_owned).to_vec();
        let reaction = Reaction { burst_colors: colors, ..Default::default() };
        assert_eq!(burst(&reaction).colors, [0xf0ca59]);
    }
}
