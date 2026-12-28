//! How people are shown everywhere.

use turbocord_model::{CustomStatus, Presence as Known, Status};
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

/// The emoji and the text of a custom status. A custom emoji cannot be drawn in a line of
/// text: its name says little.
fn line(emoji: Option<String>, text: Option<&String>) -> Option<String> {
    let text = text.filter(|t| !t.trim().is_empty()).cloned();
    let parts: Vec<_> = [emoji, text].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// The custom status of an account of ours.
pub fn custom_text(status: &CustomStatus) -> Option<String> {
    let emoji = status.emoji_name.clone().filter(|_| status.emoji_id.is_none());
    line(emoji, status.text.as_ref())
}

/// The custom status, else what someone is doing.
pub fn status_text(presence: &Known) -> Option<String> {
    const CUSTOM: u8 = 4;
    let custom = presence.activities.iter().find(|a| a.kind == CUSTOM).and_then(|a| {
        let emoji = a.emoji.as_ref().filter(|e| e.id.is_none()).and_then(|e| e.name.clone());
        line(emoji, a.state.as_ref())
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
    #[test]
    fn our_own_status_reads_the_same() {
        let read = |status| custom_text(&serde_json::from_value(status).unwrap());
        assert_eq!(read(json!({ "text": "away", "emoji_name": "🌴" })).as_deref(), Some("🌴 away"));
        assert_eq!(read(json!({ "text": "", "emoji_name": "🌴" })).as_deref(), Some("🌴"));
        let custom = json!({ "text": "away", "emoji_name": "palm", "emoji_id": "7" });
        assert_eq!(read(custom).as_deref(), Some("away"), "a custom emoji cannot be drawn there");
        assert_eq!(read(json!({ "text": " " })), None);
    }
}
