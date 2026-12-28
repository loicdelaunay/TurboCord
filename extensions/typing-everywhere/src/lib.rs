//! Shows who is typing next to channels and guilds.

use std::collections::HashSet;
use turbocord_plugin_sdk::*;

/// Servers only announce the start of typing, repeated while it lasts.
const LIFETIME_MS: u64 = 10_000;
/// Large communities: enough to fill every visible row.
const MAX_TYPING: usize = 500;

struct Entry {
    typing: Typing,
    expires: u64,
}

#[derive(Default)]
struct TypingEverywhere {
    /// Oldest first.
    entries: Vec<Entry>,
    shown: HashSet<Target>,
}

impl Plugin for TypingEverywhere {
    fn on_event(&mut self, event: Event) {
        let now = now();
        match event {
            Event::TypingStart(typing) => {
                let expires = now + LIFETIME_MS;
                if let Some(entry) = self.entries.iter_mut().find(|e| same(&e.typing, &typing)) {
                    // Already drawn, and the armed timer looks again later.
                    entry.expires = expires;
                    return;
                }
                if self.entries.len() == MAX_TYPING {
                    return;
                }
                self.entries.push(Entry { typing: typing.clone(), expires });
                self.draw(targets(&typing));
            }
            Event::TypingStop(typing) => {
                self.entries.retain(|e| !same(&e.typing, &typing));
                self.draw(targets(&typing));
            }
            Event::Timer => {
                let expired: Vec<_> = self.entries.extract_if(.., |e| e.expires <= now).collect();
                self.draw(expired.iter().flat_map(|e| targets(&e.typing)));
            }
            Event::SettingsChanged => {
                let current = self.entries.iter().flat_map(|e| targets(&e.typing));
                let all: Vec<_> = current.chain(self.shown.iter().copied()).collect();
                self.draw(all);
            }
            _ => return,
        }
        let next = self.entries.iter().map(|e| e.expires).min();
        set_timer(next.map(|at| u32::try_from(at.saturating_sub(now)).unwrap_or(u32::MAX)));
    }
}

impl TypingEverywhere {
    fn draw(&mut self, targets: impl IntoIterator<Item = Target>) {
        let hide_own = bool_setting("hide-own");
        let max = number_setting("max-avatars").max(1) as usize;
        let guilds = bool_setting("guild-badges");
        for target in targets.into_iter().collect::<HashSet<_>>() {
            // Someone may be typing in several channels of a guild.
            let mut seen = HashSet::new();
            let users: Vec<&User> = self
                .entries
                .iter()
                .map(|e| &e.typing)
                .filter(|t| match target {
                    Target::Guild(guild) => guilds && t.guild == Some(guild),
                    Target::Channel(channel) => t.channel == channel,
                    _ => false,
                })
                .map(|t| &t.user)
                .filter(|u| !(hide_own && u.me) && seen.insert(u.id))
                .collect();
            let decoration = (!users.is_empty()).then(|| Decoration {
                color: Color::Primary,
                avatars: users.iter().take(max).map(|u| u.id).collect(),
                badge: (users.len() > max).then(|| Label::text(format!("+{}", users.len() - max))),
                tooltip: Some(tooltip(&users)),
                ..Decoration::default()
            });
            let shown = decoration.is_some();
            if decorate(target, decoration.as_ref()).is_ok() && shown {
                self.shown.insert(target);
            } else {
                self.shown.remove(&target);
            }
        }
    }
}

/// The rows that show this person.
fn targets(typing: &Typing) -> impl Iterator<Item = Target> + use<> {
    [Some(Target::Channel(typing.channel)), typing.guild.map(Target::Guild)].into_iter().flatten()
}

fn same(a: &Typing, b: &Typing) -> bool {
    a.user.id == b.user.id && a.channel == b.channel
}

fn tooltip(users: &[&User]) -> String {
    const NAMED: usize = 5;
    let mut text = users.iter().take(NAMED).map(|u| u.name.as_str()).collect::<Vec<_>>().join(", ");
    if users.len() > NAMED {
        text += &format!(" {} {}", tr("et", "and"), users.len() - NAMED);
        text += tr(" autres", " more");
    }
    text + if users.len() == 1 { tr(" écrit…", " is typing…") } else { tr(" écrivent…", " are typing…") }
}

export_plugin!(TypingEverywhere);
