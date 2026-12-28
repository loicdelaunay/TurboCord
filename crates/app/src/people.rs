//! How people are shown everywhere.

use turbocord_model::{Presence as Known, Status};
use turbocord_ui::avatar::Presence;

/// Nothing is known of people who are offline.
pub fn presence(status: Option<Status>) -> Presence {
    match status {
        Some(Status::Online) => Presence::Online,
        Some(Status::Idle) => Presence::Idle,
        Some(Status::Dnd) => Presence::DoNotDisturb,
        Some(Status::Invisible | Status::Offline) | None => Presence::Offline,
    }
}

/// The custom status, else what someone is doing.
pub fn status_text(presence: &Known) -> Option<String> {
    const CUSTOM: u8 = 4;
    let filled = |text: &Option<String>| text.clone().filter(|t| !t.trim().is_empty());
    let custom = presence.activities.iter().find(|a| a.kind == CUSTOM).and_then(|a| {
        // A custom emoji cannot be drawn in a line of text: its name says little.
        let emoji = a.emoji.as_ref().filter(|e| e.id.is_none()).and_then(|e| e.name.clone());
        let parts: Vec<_> = [emoji, filled(&a.state)].into_iter().flatten().collect();
        (!parts.is_empty()).then(|| parts.join(" "))
    });
    custom.or_else(|| presence.activities.iter().find(|a| a.kind != CUSTOM).map(|a| a.name.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_custom_status_comes_before_a_game() {
        let read = |activities| {
            let known: Known = serde_json::from_value(json!({ "status": "online", "activities": activities })).unwrap();
            status_text(&known)
        };
        let game = json!({ "name": "Chess", "type": 0 });
        let custom = json!({ "name": "Custom Status", "type": 4, "state": "away", "emoji": { "name": "🌴" } });
        assert_eq!(read(json!([game, custom])).as_deref(), Some("🌴 away"));
        let empty = json!({ "name": "Custom Status", "type": 4, "state": " " });
        assert_eq!(read(json!([empty, game])).as_deref(), Some("Chess"));
        assert_eq!(read(json!([])), None);
    }
}
