//! Which of the pages of official Discord the server of a guild can fill. Others are asked once,
//! when the settings open: those that refuse have no page, and nobody is told of an error.

use super::{is_official, permissions};
use crate::shared::{AppExt, with_window};
use gpui_kit::{App, AsyncApp, Global};
use std::collections::HashMap;
use turbocord_core::Key;
use turbocord_model::Permissions as P;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Offers {
    pub automod: bool,
    pub integrations: bool,
    pub templates: bool,
    pub onboarding: bool,
    pub rules: bool,
}

impl Offers {
    pub const ALL: Self = Self { automod: true, integrations: true, templates: true, onboarding: true, rules: true };
}

/// What was learnt, by guild. Kept until the application closes.
#[derive(Default)]
struct Served(HashMap<Key, Offers>);

impl Global for Served {}

/// What a guild can have: the routes of its server, and the features it turned on.
pub fn offers(guild: Key, cx: &App) -> Offers {
    let served = if is_official(guild, cx) {
        Offers::ALL
    } else {
        cx.try_global::<Served>().and_then(|s| s.0.get(&guild)).copied().unwrap_or_default()
    };
    cx.core().read(|s| {
        let features = s.guild(guild).map_or(&[][..], |g| &g.info.features);
        let has = |feature: &str| features.iter().any(|f| f == feature);
        // Discord keeps these two for communities, or for those that had them before.
        let community = has("COMMUNITY");
        Offers {
            onboarding: served.onboarding && (community || has("GUILD_ONBOARDING")),
            rules: served.rules && (community || has("MEMBER_VERIFICATION_GATE_ENABLED")),
            ..served
        }
    })
}

/// Asks a server that is not official, the first time.
pub fn learn(guild: Key, cx: &mut App) {
    let manages = permissions(guild, cx).contains(P::MANAGE_GUILD);
    if !manages || is_official(guild, cx) || cx.default_global::<Served>().0.contains_key(&guild) {
        return;
    }
    cx.default_global::<Served>().0.insert(guild, Offers::default());
    let core = cx.core().clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let (automod, integrations, templates, onboarding, rules) = futures::join!(
            core.automod_rules(guild),
            core.integrations(guild),
            core.guild_templates(guild),
            core.onboarding(guild),
            core.member_verification(guild),
        );
        let found = Offers {
            automod: automod.is_ok(),
            // Some answer with an empty list to please clients, ours among them, and have no applications.
            integrations: integrations.is_ok_and(|all| !all.is_empty()),
            templates: templates.is_ok(),
            onboarding: onboarding.is_ok(),
            rules: rules.is_ok(),
        };
        cx.update(|cx| {
            cx.default_global::<Served>().0.insert(guild, found);
            if found != Offers::default() {
                // The list of pages is read at each drawing.
                with_window(cx, |window, _| window.refresh());
            }
        });
    })
    .detach();
}

/// Whether a guild has a feature, by its name on the wire.
pub fn has_feature(guild: Key, feature: &str, cx: &App) -> bool {
    cx.core().read(|s| s.guild(guild).is_some_and(|g| g.info.features.iter().any(|f| f == feature)))
}
