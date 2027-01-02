mod common;

use common::*;
use parking_lot::Mutex;
use serde_json::json;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use turbocord_client::*;
use turbocord_model::{Emoji, MessageFlags, Overwrite, Permissions, RoleColors, Snowflake};

const C: Snowflake = Snowflake(1);
const M: Snowflake = Snowflake(2);

#[tokio::test]
async fn requests_are_honest_and_authenticated() {
    let mock = Mock::new(|_, _| answer(200, json!([message(2, "hi")]))).await;
    let options = RestOptions { locale: Some("fr".into()), inspector: None };
    let rest = Rest::new(mock.endpoints(), Some(Token::new(TOKEN).unwrap()), options).unwrap();
    let found = rest.messages(C, Page::Before(M), 50).await.unwrap();
    assert_eq!(found[0].content, "hi");
    let seen = &mock.seen()[0];
    assert_eq!(seen.line(), "GET /api/v9/channels/1/messages?limit=50&before=2");
    assert_eq!(seen.header("authorization"), Some(TOKEN));
    assert_eq!(seen.header("user-agent"), Some(USER_AGENT));
    assert_eq!(seen.header("x-discord-locale"), Some("fr"));
    assert_eq!(seen.header("origin"), None);
    assert_eq!(seen.header("x-super-properties"), None);
}

#[tokio::test]
async fn redirects_never_carry_the_token_away() {
    let other = Mock::new(|_, _| answer(200, "[]")).await;
    let target = format!("{}/api/v9/steal", other.origin);
    let mock = Mock::new(move |_, _| answer_with(307, &[("location", &target)], "")).await;
    assert!(matches!(mock.rest().messages(C, Page::Latest, 50).await, Err(Error::Redirected)));
    assert!(other.seen().is_empty());
}

#[tokio::test]
async fn rate_limits_are_waited_for() {
    let mock = Mock::new(|_, before| match before {
        0 => answer(429, json!({ "message": "slow", "retry_after": 0.3, "global": false })),
        1 => answer_with(429, &[("retry-after", "0")], "not json"),
        _ => answer(200, message(3, "ok")),
    })
    .await;
    let start = Instant::now();
    let sent = mock.rest().send_message(C, &NewMessage::text("ok")).await.unwrap();
    assert_eq!(sent.id, Snowflake(3));
    assert!(start.elapsed() >= Duration::from_millis(300));
    let seen = mock.seen();
    // The same message, not three different ones.
    assert_eq!(seen.len(), 3);
    assert_eq!(seen[0].json()["nonce"], seen[2].json()["nonce"]);
}

#[tokio::test]
async fn rate_limits_are_not_retried_forever() {
    let mock = Mock::new(|_, _| answer(429, json!({ "retry_after": 0.01 }))).await;
    assert!(matches!(mock.rest().typing(C).await, Err(Error::RateLimited { retry_after: Some(_) })));
    assert_eq!(mock.seen().len(), 5);

    // Discord's front end bans without a delay: insisting would make it worse.
    let banned = Mock::new(|_, _| answer(429, "<html>")).await;
    assert!(matches!(banned.rest().typing(C).await, Err(Error::RateLimited { retry_after: None })));
    assert_eq!(banned.seen().len(), 1);

    let long = Mock::new(|_, _| answer(429, json!({ "retry_after": 900, "global": true }))).await;
    let rest = long.rest();
    let start = Instant::now();
    assert!(matches!(rest.typing(C).await, Err(Error::RateLimited { .. })));
    // Known from then on, for every route.
    assert!(matches!(rest.me().await, Err(Error::RateLimited { .. })));
    assert_eq!(long.seen().len(), 1);
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn exhausted_buckets_are_respected_before_being_refused() {
    let headers = [
        ("x-ratelimit-limit", "1"),
        ("x-ratelimit-remaining", "0"),
        ("x-ratelimit-reset-after", "1"),
        ("x-ratelimit-bucket", "b"),
    ];
    let mock = Mock::new(move |_, _| answer_with(204, &headers, "")).await;
    let rest = mock.rest();
    let start = Instant::now();
    rest.typing(C).await.unwrap();
    // Another channel does not wait.
    rest.typing(M).await.unwrap();
    assert!(start.elapsed() < Duration::from_millis(900));
    rest.typing(C).await.unwrap();
    assert!(start.elapsed() >= Duration::from_millis(990));
}

#[tokio::test]
async fn messages_of_a_channel_stay_in_order() {
    let mock = Mock::new(|seen, before| match before {
        0 => answer(429, json!({ "retry_after": 0.1 })),
        _ => answer(200, message(3, seen.json()["content"].as_str().unwrap())),
    })
    .await;
    let rest = mock.rest();
    let send = |text: &'static str| {
        let rest = rest.clone();
        async move { rest.send_message(C, &NewMessage::text(text)).await.unwrap() }
    };
    futures::join!(send("a"), send("b"), send("c"));
    let order: Vec<_> = mock.seen().iter().map(|s| s.json()["content"].as_str().unwrap().to_owned()).collect();
    assert_eq!(order, ["a", "a", "b", "c"]);
}

#[tokio::test]
async fn many_channels_are_read_at_once_or_one_by_one() {
    let read: Vec<_> = (1..=250).map(|n| (Snowflake(n), Snowflake(1000 + n))).collect();
    let mock = Mock::new(|_, _| answer(204, "")).await;
    mock.rest().ack_many(&read).await.unwrap();
    let seen = mock.seen();
    assert!(seen.iter().all(|s| s.line() == "POST /api/v9/read-states/ack-bulk"));
    let sizes: Vec<_> = seen.iter().map(|s| s.json()["read_states"].as_array().unwrap().len()).collect();
    assert_eq!(sizes, [100, 100, 50]);
    let last = json!({ "channel_id": "250", "message_id": "1250", "read_state_type": 0 });
    assert_eq!(seen[2].json()["read_states"][49], last);

    // A server without it, where a channel vanished meanwhile.
    let simple = Mock::new(|seen, _| match seen.line() {
        l if l.contains("ack-bulk") || l.contains("/channels/2/") => {
            answer(404, json!({ "message": "404", "code": 0 }))
        }
        _ => answer(200, json!({ "token": null })),
    })
    .await;
    simple.rest().ack_many(&read[..3]).await.unwrap();
    let lines: Vec<_> = simple.seen().iter().skip(1).map(|s| s.line().to_owned()).collect();
    let expected = (1..=3).map(|n| format!("POST /api/v9/channels/{n}/messages/{}/ack", 1000 + n));
    assert_eq!(lines, expected.collect::<Vec<_>>());
}

#[tokio::test]
async fn failures_are_told_apart() {
    let mock = Mock::new(|seen, _| match seen.path.as_str() {
        "/api/v9/users/@me" => answer(400, json!({ "code": 40001, "message": "Unauthorized" })),
        "/api/v9/invites/x" => {
            answer(400, json!({ "captcha_key": ["captcha-required"], "captcha_service": "hcaptcha" }))
        }
        _ => answer(403, json!({ "code": 50013, "message": "Missing Permissions" })),
    })
    .await;
    let rest = mock.rest();
    assert!(matches!(rest.me().await, Err(Error::Unauthorized)));
    assert!(matches!(rest.accept_invite("x", None).await, Err(Error::Captcha)));
    let refused = rest.delete_message(C, M).await.unwrap_err();
    assert_eq!(
        (refused.api_code(), refused.to_string()),
        (50013, "the instance answered 403: Missing Permissions".into())
    );
    // Nothing is tried again behind the user's back.
    assert_eq!(mock.seen().len(), 3);
}

#[tokio::test]
async fn reading_survives_a_hiccup_but_writing_is_not_repeated() {
    let mock = Mock::new(|_, before| if before == 0 { answer(502, "") } else { answer(200, "[]") }).await;
    assert!(mock.rest().messages(C, Page::Latest, 1).await.unwrap().is_empty());
    let mock = Mock::new(|_, _| answer(502, "")).await;
    assert!(matches!(mock.rest().send_message(C, &NewMessage::text("x")).await, Err(Error::Api { status: 502, .. })));
    assert_eq!(mock.seen().len(), 1);
}

#[tokio::test]
async fn sensitive_actions_ask_for_a_second_factor() {
    let mock = Mock::new(|seen, _| match (seen.path.as_str(), seen.header("x-discord-mfa-authorization")) {
        ("/api/v9/mfa/finish", _) => answer(200, json!({ "token": "proof" })),
        (_, Some("proof")) => answer(204, ""),
        _ => answer(401, json!({ "code": 60003, "mfa": { "ticket": "t", "methods": [{ "type": "totp" }] } })),
    })
    .await;
    let rest = mock.rest();
    let Err(Error::MfaRequired(challenge)) = rest.delete_guild(C).await else { panic!() };
    assert_eq!(challenge.methods, [MfaMethod::Totp]);
    rest.verify_mfa(&challenge, MfaMethod::Totp, "123456").await.unwrap();
    rest.delete_guild(C).await.unwrap();
    assert_eq!(mock.seen()[1].json(), json!({ "ticket": "t", "mfa_type": "totp", "data": "123456" }));
}

#[tokio::test]
async fn paths_bodies_and_reasons() {
    let mock = Mock::new(|_, _| answer(200, "{}")).await;
    let rest = mock.rest();
    let thumb = Emoji { name: Some("👍".into()), ..Default::default() };
    let custom = Emoji { id: Some(Snowflake(9)), name: Some("yes".into()), ..Default::default() };
    rest.react(C, M, &thumb).await.unwrap();
    rest.unreact(C, M, &custom, Some(Snowflake(7))).await.unwrap();
    rest.revoke_invite("a/b?c").await.unwrap();
    rest.because("spam é").kick(C, M).await.unwrap();
    rest.kick(C, M).await.unwrap();
    let overwrite = Overwrite { id: M, allow: Permissions::VIEW_CHANNEL, ..Default::default() };
    rest.set_overwrite(C, &overwrite).await.unwrap();
    rest.vote(C, M, &[1, 2]).await.unwrap();
    rest.request_friend("@loic#1234").await.unwrap();
    rest.block(M).await.unwrap();
    rest.edit_channel(C, &ChannelEdit { topic: Some(None), name: Some("x".into()), ..Default::default() })
        .await
        .unwrap();
    let forwarded = NewMessage::forward(None, C, M);
    rest.send_message(M, &forwarded).await.unwrap();

    let seen = mock.seen();
    let lines: Vec<_> = seen.iter().map(Seen::line).collect();
    assert_eq!(lines[0], "PUT /api/v9/channels/1/messages/2/reactions/%F0%9F%91%8D/@me");
    assert_eq!(lines[1], "DELETE /api/v9/channels/1/messages/2/reactions/yes%3A9/7");
    assert_eq!(lines[2], "DELETE /api/v9/invites/a%2Fb%3Fc");
    assert_eq!(seen[3].header("x-audit-log-reason"), Some("spam%20%C3%A9"));
    assert_eq!(seen[4].header("x-audit-log-reason"), None);
    assert_eq!(seen[5].json(), json!({ "id": "2", "type": 0, "allow": "1024", "deny": "0" }));
    assert_eq!(seen[6].json(), json!({ "answer_ids": ["1", "2"] }));
    assert_eq!(seen[7].json(), json!({ "username": "loic", "discriminator": "1234" }));
    assert_eq!(seen[8].json(), json!({ "type": 2 }));
    assert_eq!(seen[9].json(), json!({ "topic": null, "name": "x" }));
    assert_eq!(seen[10].json()["message_reference"], json!({ "type": 1, "channel_id": "1", "message_id": "2" }));
}

#[tokio::test]
async fn search_waits_for_the_index() {
    let mock = Mock::new(|_, before| match before {
        0 => answer(202, json!({ "code": 110000, "retry_after": 0.05 })),
        _ => answer(200, json!({ "total_results": 1, "messages": [[message(2, "found")]], "threads": null })),
    })
    .await;
    let query =
        SearchQuery { content: "a b".into(), authors: vec![C, M], has: vec!["link".into()], ..Default::default() };
    let results = mock.rest().search_guild(C, &query).await.unwrap();
    assert_eq!((results.total, results.messages[0].content.as_str()), (1, "found"));
    assert_eq!(mock.seen()[1].path, "/api/v9/guilds/1/messages/search?author_id=1&author_id=2&has=link&content=a+b");
}

#[tokio::test]
async fn pins_fall_back_to_the_former_route() {
    let mock = Mock::new(|seen, _| {
        if seen.path.ends_with("/messages/pins") {
            answer(404, json!({ "code": 0, "message": "404: Not Found" }))
        } else {
            answer(200, json!([message(2, "pinned")]))
        }
    })
    .await;
    assert_eq!(mock.rest().pins(C).await.unwrap()[0].content, "pinned");
}

fn upload(dir: &std::path::Path) -> Upload {
    let path = dir.join("big file.bin");
    std::fs::write(&path, vec![7u8; 300_000]).unwrap();
    Upload { description: Some("alt".into()), ..Upload::file(&path).unwrap() }
}

#[tokio::test]
async fn files_go_to_the_storage_without_the_token() {
    let dir = tempdir("cloud");
    let storage = Mock::new(|_, before| answer(if before == 0 { 503 } else { 200 }, "")).await;
    let address = format!("{}/put?signature=x", storage.origin);
    let mock = Mock::new(move |seen, _| {
        if seen.path.ends_with("/attachments") {
            let slot = |i: usize| json!({ "id": i, "upload_url": address, "upload_filename": format!("up/{i}") });
            answer(200, json!({ "attachments": [slot(0), slot(1)] }))
        } else {
            answer(200, message(3, ""))
        }
    })
    .await;
    let steps = Arc::<Mutex<Vec<(u64, u64)>>>::default();
    let log = steps.clone();
    let progress: Progress = Arc::new(move |sent, total| log.lock().push((sent, total)));
    let pasted = Upload {
        source: UploadSource::Memory(bytes::Bytes::from_static(b"abc")),
        filename: "p.png".into(),
        description: None,
        voice: None,
    };
    mock.rest().send_files(C, &NewMessage::text("files"), &[upload(&dir), pasted], Some(progress)).await.unwrap();

    let put = storage.seen();
    assert_eq!(put.iter().map(|s| s.body.len()).collect::<Vec<_>>(), [300_000, 300_000, 3]);
    assert_eq!(put[1].header("content-length"), Some("300000"));
    assert!(put.iter().all(|s| s.method == "PUT" && s.header("authorization").is_none()));
    let seen = mock.seen();
    assert_eq!(seen[0].json()["files"][0], json!({ "id": "0", "filename": "big file.bin", "file_size": 300_000 }));
    let expected = json!([
        { "id": "0", "filename": "big file.bin", "uploaded_filename": "up/0", "description": "alt" },
        { "id": "1", "filename": "p.png", "uploaded_filename": "up/1" },
    ]);
    assert_eq!(seen[1].json()["attachments"], expected);
    let steps = steps.lock();
    assert_eq!(steps.last(), Some(&(300_003, 300_003)));
    assert!(steps.len() > 6);
}

#[tokio::test]
async fn a_voice_message_says_its_length_and_its_shape() {
    let mock =
        Mock::new(
            |seen, _| {
                if seen.path.ends_with("/attachments") { answer(404, "") } else { answer(200, message(3, "")) }
            },
        )
        .await;
    let voice = VoiceInfo { duration_secs: 2.5, waveform: "AP8Q".into() };
    let recorded = Upload {
        source: UploadSource::Memory(bytes::Bytes::from_static(b"OggS")),
        filename: "voice-message.ogg".into(),
        description: None,
        voice: Some(voice),
    };
    let mut sent = NewMessage::text("");
    sent.flags = MessageFlags::IS_VOICE_MESSAGE;
    mock.rest().send_files(C, &sent, &[recorded], None).await.unwrap();
    let body = mock.seen()[1].body.clone();
    let body = String::from_utf8_lossy(&body);
    let announced = r#"{"id":"0","filename":"voice-message.ogg","duration_secs":2.5,"waveform":"AP8Q"}"#;
    assert!(body.contains(announced) && body.contains(r#""flags":8192"#), "{body}");
    assert!(body.contains("audio/ogg"), "what it is read for depends on it: {body}");
}

#[tokio::test]
async fn the_soundboard_and_the_statuses() {
    let mock = Mock::new(|seen, _| match seen.path.rsplit('/').next() {
        Some("soundboard-sounds") if seen.method == "GET" => {
            answer(200, json!({ "items": [{ "sound_id": "5", "name": "Yay" }] }))
        }
        Some("soundboard-sounds") => answer(200, json!({ "sound_id": "6", "name": "New" })),
        Some("5") => answer(200, "ID3"),
        _ => answer(204, ""),
    })
    .await;
    let (rest, guild) = (mock.rest(), Snowflake(8));
    assert_eq!(rest.sounds(guild).await.unwrap()[0].name, "Yay");
    rest.play_sound(C, Snowflake(5), Some(guild)).await.unwrap();
    rest.play_sound(C, Snowflake(1), None).await.unwrap();
    let edit = SoundEdit { name: Some("New".into()), emoji_name: Some(Some("🦆".into())), ..Default::default() };
    rest.create_sound(guild, &SoundData::new(b"OggS").unwrap(), &edit).await.unwrap();
    rest.set_voice_status(C, None).await.unwrap();
    assert_eq!(rest.sound_file(Snowflake(5)).await.unwrap(), b"ID3");
    let seen = mock.seen();
    assert_eq!(seen[1].path, format!("/api/v9/channels/{C}/send-soundboard-sound"));
    assert_eq!(seen[1].json(), json!({ "sound_id": "5", "source_guild_id": "8" }));
    assert_eq!(seen[2].json(), json!({ "sound_id": "1" }));
    let made = json!({ "name": "New", "emoji_name": "🦆", "sound": "data:audio/ogg;base64,T2dnUw==" });
    assert_eq!(seen[3].json(), made);
    assert_eq!((seen[4].method.as_str(), seen[4].json()), ("PUT", json!({ "status": null })));
    assert!(seen[5].header("authorization").is_none(), "the CDN never gets it");
}

#[tokio::test]
async fn places_on_a_stage() {
    let mock = Mock::new(|seen, _| {
        if seen.path.contains("stage-instances") { answer(200, json!({ "id": "1" })) } else { answer(204, "") }
    })
    .await;
    let (rest, guild, user) = (mock.rest(), Snowflake(8), Snowflake(9));
    rest.ask_to_speak(guild, C, Some("2027-01-01T00:00:00Z")).await.unwrap();
    rest.ask_to_speak(guild, C, None).await.unwrap();
    rest.speak_on_stage(guild, C, true).await.unwrap();
    rest.let_speak(guild, C, user, false).await.unwrap();
    rest.start_stage(C, "News", true).await.unwrap();
    rest.rename_stage(C, "Old news").await.unwrap();
    rest.end_stage(C).await.unwrap();
    let seen = mock.seen();
    let channel = C.to_string();
    let raised = json!({ "channel_id": channel, "request_to_speak_timestamp": "2027-01-01T00:00:00Z" });
    assert_eq!((seen[0].method.as_str(), seen[0].json()), ("PATCH", raised));
    assert_eq!(seen[1].json(), json!({ "channel_id": channel, "request_to_speak_timestamp": null }));
    let speaks = json!({ "channel_id": channel, "suppress": false, "request_to_speak_timestamp": null });
    assert_eq!(seen[2].json(), speaks);
    assert_eq!(seen[3].path, "/api/v9/guilds/8/voice-states/9");
    assert_eq!(seen[3].json(), json!({ "channel_id": channel, "suppress": true }));
    let start = json!({ "channel_id": channel, "topic": "News", "privacy_level": 2, "send_start_notification": true });
    assert_eq!(seen[4].json(), start);
    let lines: Vec<_> = seen[5..].iter().map(|s| format!("{} {}", s.method, s.path)).collect();
    assert_eq!(lines, [5, 6].map(|i| format!("{} /api/v9/stage-instances/{C}", ["PATCH", "DELETE"][i - 5])));
}

#[tokio::test]
async fn files_travel_with_the_message_on_simpler_servers() {
    let dir = tempdir("inline");
    let mock = Mock::new(|seen, _| {
        if seen.path.ends_with("/attachments") { answer(404, "not here") } else { answer(200, message(3, "")) }
    })
    .await;
    let rest = mock.rest();
    for _ in 0..2 {
        rest.send_files(C, &NewMessage::text("files"), &[upload(&dir)], None).await.unwrap();
    }
    let seen = mock.seen();
    // Asked once, then remembered.
    assert_eq!(seen.len(), 3);
    let body = String::from_utf8_lossy(&seen[1].body);
    assert!(seen[1].header("content-type").unwrap().starts_with("multipart/form-data"));
    assert!(body.contains("name=\"payload_json\"") && body.contains("name=\"files[0]\"; filename=\"big file.bin\""));
    assert!(body.contains(r#""attachments":[{"id":"0","filename":"big file.bin","description":"alt"}]"#));
    assert!(body.len() > 300_000);
}

#[tokio::test]
async fn files_of_a_refused_message_are_deleted() {
    let dir = tempdir("refused");
    let storage = Mock::new(|_, _| answer(200, "")).await;
    let address = storage.origin.clone();
    let mock = Mock::new(move |seen, _| match seen.method.as_str() {
        "DELETE" => answer(204, ""),
        _ if seen.path.ends_with("/attachments") => {
            answer(200, json!({ "attachments": [{ "upload_url": address, "upload_filename": "a/b c" }] }))
        }
        _ => answer(403, json!({ "code": 50013, "message": "Missing Permissions" })),
    })
    .await;
    let rest = mock.rest();
    assert_eq!(rest.send_files(C, &NewMessage::text("x"), &[upload(&dir)], None).await.unwrap_err().api_code(), 50013);
    for _ in 0..200 {
        if mock.seen().len() == 3 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert_eq!(mock.seen()[2].line(), "DELETE /api/v9/attachments/a%2Fb%20c");
}

#[tokio::test]
async fn upload_problems_are_reported() {
    let mock = Mock::new(|seen, _| {
        if seen.path.ends_with("/attachments") {
            answer(200, json!({ "attachments": [{ "upload_url": "http://example.com/x", "upload_filename": "x" }] }))
        } else {
            answer(200, message(3, ""))
        }
    })
    .await;
    let missing = Upload::file("/nowhere/x.png").unwrap();
    assert!(matches!(mock.rest().send_files(C, &NewMessage::text(""), &[missing], None).await, Err(Error::File(_))));
    assert!(mock.seen().is_empty());
    let dir = tempdir("problems");
    let sent = mock.rest().send_files(C, &NewMessage::text(""), &[upload(&dir)], None).await;
    assert!(matches!(sent, Err(Error::InsecureAddress)), "{sent:?}");
}

#[tokio::test]
async fn the_inspector_sees_no_secret() {
    let mock = Mock::new(|seen, _| match seen.path.as_str() {
        "/api/v9/auth/login" => answer(200, json!({ "token": "new-secret" })),
        _ => answer(200, json!({ "id": "1", "username": "loic", "email": "private@example.com" })),
    })
    .await;
    let records = Arc::new(Records::default());
    let options = RestOptions { inspector: Some(records.clone()), locale: None };
    let rest = Rest::new(mock.endpoints(), Some(Token::new(TOKEN).unwrap()), options).unwrap();
    auth::login(&rest, "private@example.com", "hunter2").await.unwrap();
    rest.me().await.unwrap();
    let records = records.0.lock();
    let text = format!("{records:?}");
    for secret in ["secret", "hunter2", "private@"] {
        assert!(!text.contains(secret), "{text}");
    }
    let Record::Rest { method, path, status, received, response, attempt: 1, .. } = &records[1] else { panic!() };
    assert_eq!((method.as_str(), path.as_str(), *status), ("GET", "/users/@me", Some(200)));
    assert!(*received > 40 && response.as_ref().unwrap().contains("loic"));
}

#[tokio::test]
async fn interactions_and_edits_have_the_expected_shape() {
    let mock = Mock::new(|_, _| answer(200, "{}")).await;
    let rest = mock.rest();
    let context = InteractionContext {
        application_id: Snowflake(8),
        channel_id: C,
        guild_id: None,
        session_id: "s".into(),
        nonce: "n".into(),
    };
    let command: AppCommand = serde_json::from_value(json!({
        "id": "10", "version": "11", "application_id": "8", "name": "roll", "type": 1,
        "options": [{ "type": 4, "name": "sides", "description": "", "choices": null, "min_value": 2 }],
    }))
    .unwrap();
    let options =
        [OptionValue { kind: 4, name: "sides".into(), value: Some(6.into()), options: vec![], focused: false }];
    rest.run_command(&context, &command, &options, None).await.unwrap();
    rest.use_component(&context, (M, Default::default()), 2, "ok", &[]).await.unwrap();
    let seen = mock.seen();
    assert_eq!(
        seen[0].json(),
        json!({
            "type": 2, "application_id": "8", "channel_id": "1", "session_id": "s", "nonce": "n",
            "data": { "id": "10", "version": "11", "name": "roll", "type": 1, "attachments": [],
                      "options": [{ "type": 4, "name": "sides", "value": 6 }] },
        })
    );
    assert_eq!(seen[1].json()["message_id"], "2");
    assert_eq!(seen[1].json()["data"], json!({ "component_type": 2, "custom_id": "ok" }));

    // A server without upload addresses gets the files of a command with it.
    let mock = Mock::new(|seen, _| answer(if seen.path.ends_with("/attachments") { 404 } else { 204 }, "")).await;
    let file = OptionValue { kind: 11, name: "file".into(), value: Some(0.into()), options: vec![], focused: false };
    let files = [upload(&tempdir("command"))];
    mock.rest().run_command_with_files(&context, &command, &[file], &files, None).await.unwrap();
    let body = String::from_utf8_lossy(&mock.seen()[1].body).into_owned();
    let payload = body.lines().find(|line| line.starts_with('{')).unwrap();
    let data = &serde_json::from_str::<serde_json::Value>(payload).unwrap()["data"];
    assert_eq!(data["options"], json!([{ "type": 11, "name": "file", "value": 0 }]));
    assert_eq!(data["attachments"], json!([{ "id": "0", "filename": "big file.bin", "description": "alt" }]));
}

#[tokio::test]
async fn administration() {
    let mock = Mock::new(|_, _| answer(200, "{}")).await;
    let rest = mock.rest();
    rest.delete_messages(C, &(1..=101).map(Snowflake).collect::<Vec<_>>()).await.unwrap();
    rest.set_group_nick(C, M, Some("Boss")).await.unwrap();
    let event = ScheduledEventEdit {
        name: Some("Party".into()),
        location: Some("Home".into()),
        entity_type: Some(3),
        ..Default::default()
    };
    rest.create_scheduled_event(C, &event).await.unwrap();
    rest.edit_scheduled_event(C, M, &ScheduledEventEdit { status: Some(4), ..Default::default() }).await.unwrap();
    rest.follow_scheduled_event(C, M, false).await.unwrap();
    rest.edit_webhook(M, &WebhookEdit { channel_id: Some(C), avatar: Some(None), ..Default::default() }).await.unwrap();
    let seen = mock.seen();
    assert_eq!(seen[0].line(), "POST /api/v9/channels/1/messages/bulk-delete");
    assert_eq!(seen[0].json()["messages"].as_array().unwrap().len(), 100);
    assert_eq!(seen[1].line(), "DELETE /api/v9/channels/1/messages/101");
    assert_eq!(
        (seen[2].line().as_str(), seen[2].json()),
        ("PUT /api/v9/channels/1/recipients/2", json!({ "nick": "Boss" }))
    );
    assert_eq!(
        seen[3].json(),
        json!({ "name": "Party", "entity_type": 3, "entity_metadata": { "location": "Home" }, "privacy_level": 2 })
    );
    assert_eq!((seen[4].method.as_str(), seen[4].json()), ("PATCH", json!({ "status": 4 })));
    assert_eq!(seen[5].line(), "DELETE /api/v9/guilds/1/scheduled-events/2/users/@me");
    assert_eq!(seen[6].json(), json!({ "channel_id": "1", "avatar": null }));

    // What official Discord does not offer to people is not even asked.
    let mut endpoints = mock.endpoints();
    endpoints.quirks.official = true;
    let official = Rest::new(endpoints, None, RestOptions::default()).unwrap();
    assert!(matches!(official.delete_messages(C, &[M]).await, Err(Error::Unsupported)));
    assert!(matches!(official.set_group_nick(C, M, None).await, Err(Error::Unsupported)));
    assert!(matches!(official.delete_account(&Password::new("x")).await, Err(Error::Unsupported)));
    assert_eq!(mock.seen().len(), 7);
}

#[tokio::test]
async fn discovery_understands_every_document() {
    // Current servers.
    let mock = Mock::new(|seen, _| {
        let origin = format!("http://{}", seen.header("host").unwrap());
        match seen.path.as_str() {
            "/.well-known/spacebar/client" => answer(
                200,
                json!({ "api": { "baseUrl": origin }, "cdn": { "baseUrl": origin },
                        "gateway": { "baseUrl": origin.replace("http", "ws") } }),
            ),
            "/api/v9/policies/instance" => {
                answer(200, json!({ "instanceName": "Chez nous", "software": { "name": "turbocord-server" } }))
            }
            _ => answer(404, ""),
        }
    })
    .await;
    let host = mock.origin.trim_start_matches("http://").to_owned();
    // Without a scheme, https is tried first.
    let found = Endpoints::discover(&host).await.unwrap();
    assert_eq!(found.name, "Chez nous");
    assert_eq!(found.api.as_str(), format!("{}/api/v9", mock.origin));
    assert_eq!(found.gateway.as_str(), format!("ws://{host}/"));
    assert!(
        found.quirks.bulk_subscriptions
            && found.quirks.cdn_resize
            && !found.quirks.official
            && found.remote_auth.is_none()
    );
    let saved = serde_json::to_string(&found).unwrap();
    assert_eq!(serde_json::from_str::<Endpoints>(&saved).unwrap(), found);

    // Older ones, with and without the first document.
    for legacy in [true, false] {
        let mock = Mock::new(move |seen, _| {
            let origin = format!("http://{}", seen.header("host").unwrap());
            match seen.path.as_str() {
                "/.well-known/spacebar" if legacy => answer(200, json!({ "api": format!("{origin}/api/v9") })),
                "/api/v9/policies/instance/domains" => answer(
                    200,
                    json!({ "api": format!("{origin}/api/"), "apiEndpoint": origin, "cdn": origin,
                            "gateway": origin.replace("http", "ws") }),
                ),
                _ => answer(404, "<html>"),
            }
        })
        .await;
        let found = Endpoints::discover(&mock.origin).await.unwrap();
        assert_eq!(found.api.as_str(), format!("{}/api/v9", mock.origin));
        assert!(!found.quirks.bulk_subscriptions && !found.quirks.cdn_resize);
    }

    let empty = Mock::new(|_, _| answer(200, "<html>")).await;
    assert!(matches!(Endpoints::discover(&empty.origin).await, Err(Error::NotCompatible)));
    assert!(matches!(Endpoints::discover("http://chat.example.com").await, Err(Error::InsecureAddress)));
    assert_eq!(Endpoints::discover("https://discord.com/channels/@me").await.unwrap(), Endpoints::discord());
    let trap = Mock::new(|_, _| {
        let public = json!({ "baseUrl": "http://chat.example.com" });
        answer(200, json!({ "api": public, "cdn": public, "gateway": public }))
    })
    .await;
    assert!(matches!(Endpoints::discover(&trap.origin).await, Err(Error::InsecureAddress)));
}

fn tempdir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("turbocord-client-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[tokio::test]
async fn super_reactions_say_their_kind() {
    let mock = Mock::new(|_, _| answer(204, "")).await;
    let rest = mock.rest();
    let fire = Emoji { name: Some("🔥".into()), ..Default::default() };
    rest.react(C, M, &fire).await.unwrap();
    rest.super_react(C, M, &fire).await.unwrap();
    rest.super_unreact(C, M, &fire).await.unwrap();
    let lines: Vec<_> = mock.seen().iter().map(|s| s.line().to_owned()).collect();
    let base = "/api/v9/channels/1/messages/2/reactions/%F0%9F%94%A5";
    let expected = [format!("PUT {base}/@me"), format!("PUT {base}/@me?type=1"), format!("DELETE {base}/1/@me")];
    assert_eq!(lines, expected);
}

#[tokio::test]
async fn someone_is_ignored_where_the_server_knows_how() {
    let mock = Mock::new(|_, _| answer(204, "")).await;
    mock.rest().ignore(M, true).await.unwrap();
    mock.rest().ignore(M, false).await.unwrap();
    let lines: Vec<_> = mock.seen().iter().map(|s| s.line().to_owned()).collect();
    let route = "/api/v9/users/@me/relationships/2/ignore";
    assert_eq!(lines, [format!("PUT {route}"), format!("DELETE {route}")]);

    let old = Mock::new(|_, _| answer(404, json!({ "message": "404: Not Found", "code": 0 }))).await;
    assert!(matches!(old.rest().ignore(M, true).await, Err(Error::Unsupported)));
    let gone = Mock::new(|_, _| answer(404, json!({ "message": "Unknown User", "code": 10013 }))).await;
    assert!(matches!(gone.rest().ignore(M, true).await, Err(Error::Api { status: 404, .. })));
}

#[tokio::test]
async fn requests_from_strangers_are_answered() {
    let accepted = json!({ "id": "1", "type": 1, "is_message_request": false, "recipients": [] });
    let mock = Mock::new(move |_, _| answer(200, accepted.clone())).await;
    assert!(!mock.rest().accept_request(C).await.unwrap().is_request());
    mock.rest().refuse_request(C).await.unwrap();
    let seen = mock.seen();
    assert_eq!(seen[0].line(), "PUT /api/v9/channels/1/recipients/@me");
    assert_eq!(seen[0].json(), json!({ "consent_status": 2 }));
    assert_eq!(seen[1].line(), "DELETE /api/v9/channels/1/recipients/@me");
}

#[tokio::test]
async fn our_tag_and_the_colours_of_a_role() {
    let mock = Mock::new(|_, _| answer(200, json!({ "id": "2" }))).await;
    let rest = mock.rest();
    rest.show_tag_of(Some(C)).await.unwrap();
    rest.show_tag_of(None).await.unwrap();
    let colors = RoleColors { primary_color: 1, secondary_color: Some(2), tertiary_color: None };
    rest.edit_role(C, M, &RoleEdit { colors: Some(colors), ..Default::default() }).await.unwrap();
    let seen = mock.seen();
    assert_eq!(seen[0].line(), "PUT /api/v9/users/@me/clan");
    assert_eq!(seen[0].json(), json!({ "identity_enabled": true, "identity_guild_id": "1" }));
    assert_eq!(seen[1].json(), json!({ "identity_enabled": false, "identity_guild_id": null }));
    let colors = json!({ "primary_color": 1, "secondary_color": 2, "tertiary_color": null });
    assert_eq!(seen[2].json(), json!({ "colors": colors }));
}
