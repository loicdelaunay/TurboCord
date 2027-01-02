//! Voice messages, and what voice channels say of themselves.

use crate::{
    harness::*,
    voice::{Party, voice_channel},
};
use serde_json::{Value, json};

const VOICE: u64 = 1 << 13;

/// Sends a file ahead, as the application does, and gives how to name it.
async fn upload(client: &Client, channel: &str, name: &str) -> String {
    let files = json!({"files": [{"id": "0", "filename": name, "file_size": 4}]});
    let slot = client.post(&format!("/channels/{channel}/attachments"), files).await.ok()["attachments"][0].clone();
    client.http().put(slot["upload_url"].as_str().unwrap()).body("OggS").send().await.unwrap();
    slot["upload_filename"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn voice_messages_are_a_sound_and_nothing_else() {
    let server = TestServer::start();
    let (alice, bob) = (server.user("alice").await, server.user("bob").await);
    let carol = server.user("carol").await;
    let (guild, channel) = alice.guild("Home").await;
    alice.invite(&channel, &bob).await;
    alice.invite(&channel, &carol).await;
    let messages = format!("/channels/{channel}/messages");
    let recorded = |file: &str, shape: &str| json!({"id": "0", "filename": "voice-message.ogg", "uploaded_filename": file, "duration_secs": 2.5, "waveform": shape});
    let file = upload(&bob, &channel, "voice-message.ogg").await;
    let message = |more: Value| {
        let mut message = json!({"flags": VOICE, "content": "", "attachments": [recorded(&file, "AP8Q")]});
        for (name, value) in more.as_object().unwrap() {
            message[name] = value.clone();
        }
        message
    };
    bob.post(&messages, message(json!({"content": "words"}))).await.denied(400, 50159);
    bob.post(&messages, message(json!({"attachments": []}))).await.denied(400, 50160);
    let sent = bob.post(&messages, message(json!({}))).await.ok();
    assert_eq!(sent["flags"], json!(VOICE));
    let attachment = &sent["attachments"][0];
    assert_eq!((&attachment["duration_secs"], &attachment["waveform"]), (&json!(2.5), &json!("AP8Q")));
    assert_eq!(attachment["content_type"], "audio/ogg");
    let path = format!("{messages}/{}", sent["id"].as_str().unwrap());
    bob.patch(&path, json!({"content": "words"})).await.denied(403, 50162);

    // An ordinary file does not pass for one.
    let file = upload(&bob, &channel, "song.ogg").await;
    let sent = bob.post(&messages, json!({"attachments": [recorded(&file, "AP8Q")]})).await.ok();
    assert!(sent["attachments"][0].get("waveform").is_none_or(Value::is_null), "{sent}");

    // A permission of its own, besides that of files. Another author: five messages at once are enough.
    let deny = json!({"type": 0, "allow": "0", "deny": (1u64 << 46).to_string()});
    alice.put(&format!("/channels/{channel}/permissions/{guild}"), deny).await.ok();
    let file = upload(&carol, &channel, "voice-message.ogg").await;
    let message = json!({"flags": VOICE, "attachments": [recorded(&file, "AP8Q")]});
    carol.post(&messages, message).await.denied(403, 50173);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_voice_channel_says_what_goes_on_until_everybody_has_left() {
    let mut p = Party::of(TestServer::with(|c| c.voice.port = Some(0)), 3).await;
    let path = format!("/channels/{}/voice-status", p.voice);
    let hidden = voice_channel(&p.people[0], &p.guild, "Office").await;
    // From outside, looking after the channel is needed too.
    p.people[1].put(&path, json!({"status": "Chess"})).await.denied(403, 50013);
    p.ask(1).await;
    p.people[1].put(&path, json!({"status": "  Chess "})).await.ok();
    for i in 0..3 {
        let told = p.gateways[i].expect("VOICE_CHANNEL_STATUS_UPDATE").await;
        assert_eq!(told, json!({"id": p.voice, "guild_id": p.guild, "status": "Chess"}));
    }
    let long = "é".repeat(501);
    assert_eq!(p.people[1].put(&path, json!({"status": long})).await.status, 400);
    let log = p.people[0].get(&format!("/guilds/{}/audit-logs", p.guild)).await.ok();
    let entry = &log["audit_log_entries"][0];
    assert_eq!((&entry["action_type"], &entry["options"]["status"]), (&json!(192), &json!("Chess")));

    // Who arrives is told with the channel.
    let voice = json!(p.voice);
    let status = |channels: &Value| {
        let found = channels.as_array().unwrap().iter().find(|c| c["id"] == voice).cloned();
        found.map(|c| c["status"].clone())
    };
    let channels = format!("/guilds/{}/channels", p.guild);
    assert_eq!(status(&p.people[2].get(&channels).await.ok()), Some(json!("Chess")));
    let mut late = p.people[2].connect().await;
    drop(late.drain().await);

    // Nobody hears of a channel that they do not see.
    let everyone = json!({"type": 0, "allow": "0", "deny": "1024"});
    p.people[0].put(&format!("/channels/{hidden}/permissions/{}", p.guild), everyone).await.ok();
    p.people[0].put(&format!("/channels/{hidden}/voice-status"), json!({"status": "Budget"})).await.ok();
    assert_eq!(p.gateways[0].expect("VOICE_CHANNEL_STATUS_UPDATE").await["status"], "Budget");

    p.update(1, None, false, false).await;
    for i in [0, 2] {
        let told = p.gateways[i].expect("VOICE_CHANNEL_STATUS_UPDATE").await;
        assert_eq!(told, json!({"id": p.voice, "guild_id": p.guild, "status": null}), "and nothing of the other");
    }
    assert_eq!(status(&p.people[2].get(&channels).await.ok()).unwrap_or_default(), json!(null));
}
