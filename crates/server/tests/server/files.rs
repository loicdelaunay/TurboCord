use crate::harness::*;
use reqwest::multipart::{Form, Part};
use serde_json::{Value, json};
use std::io::Cursor;

fn png(side: u32) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(side, side).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

async fn setup(server: &TestServer) -> (Client, String) {
    let alice = server.user("alice").await;
    let (_, channel) = alice.guild("Home").await;
    (alice, channel)
}

/// Books a place for a file; its content is still to be sent.
pub async fn book(client: &Client, channel: &str, name: &str, size: usize) -> Value {
    let files = json!({"files": [{"id": "0", "filename": name, "file_size": size}]});
    client.post(&format!("/channels/{channel}/attachments"), files).await.ok()["attachments"][0].clone()
}

/// Posts a message with one file and returns it.
pub async fn send_file(client: &Client, channel: &str, name: &str, content: Vec<u8>) -> Value {
    let slot = book(client, channel, name, content.len()).await;
    let put = client.http().put(slot["upload_url"].as_str().unwrap()).body(content).send().await.unwrap();
    assert_eq!(put.status(), 200);
    let message = json!({"attachments": [{"uploaded_filename": slot["upload_filename"]}]});
    client.post(&format!("/channels/{channel}/messages"), message).await.ok()
}

#[tokio::test]
async fn upload_then_download() {
    let server = TestServer::start();
    let (alice, channel) = setup(&server).await;
    let content = png(300);
    let files = json!({"files": [{"id": "0", "filename": "../été.png", "file_size": content.len()}]});
    let slot = alice.post(&format!("/channels/{channel}/attachments"), files).await.ok()["attachments"][0].clone();
    let message = json!({"attachments": [{"id": "0", "uploaded_filename": slot["upload_filename"]}]});
    let messages = format!("/channels/{channel}/messages");
    alice.post(&messages, message.clone()).await.denied(400, 50035);

    // No token there, as on Discord.
    let put = |body: Vec<u8>| alice.http().put(slot["upload_url"].as_str().unwrap()).body(body).send();
    assert_eq!(put(vec![0; content.len() + 1]).await.unwrap().status(), 413);
    assert_eq!(put(content.clone()).await.unwrap().status(), 200);
    assert_eq!(put(content.clone()).await.unwrap().status(), 404, "written once");

    let sent = alice.post(&messages, message.clone()).await.ok()["attachments"][0].clone();
    assert_eq!(
        (&sent["filename"], &sent["width"], &sent["content_type"]),
        (&json!("_été.png"), &json!(300), &json!("image/png"))
    );
    alice.post(&messages, message).await.denied(400, 50035);
    let url = sent["url"].as_str().unwrap();
    let r = alice.http().get(url).send().await.unwrap();
    assert_eq!(r.headers()["x-content-type-options"], "nosniff");
    assert!(r.headers()["content-disposition"].to_str().unwrap().starts_with("inline"));
    assert_eq!(r.bytes().await.unwrap(), content);
    let part = alice.http().get(url).header("range", "bytes=1-3").send().await.unwrap();
    assert_eq!((part.status().as_u16(), part.bytes().await.unwrap().as_ref()), (206, &b"PNG"[..]));
    let small = alice.http().get(format!("{url}?width=64&height=64")).send().await.unwrap().bytes().await.unwrap();
    assert_eq!(image::load_from_memory(&small).unwrap().width(), 64);
    // Neither another name nor another channel leads to it.
    for bad in [url.replace("%C3%A9t", "x"), url.replace(&channel, "1")] {
        assert_eq!(alice.http().get(bad).send().await.unwrap().status(), 404);
    }
}

#[tokio::test]
async fn files_sent_with_the_message_cannot_run() {
    let server = TestServer::start();
    let (alice, channel) = setup(&server).await;
    let send = async |name: &str, content: &'static [u8]| {
        let form = Form::new()
            .text(
                "payload_json",
                json!({"content": "look", "attachments": [{"id": 0, "description": "alt"}]}).to_string(),
            )
            .part("files[0]", Part::bytes(content).file_name(name.to_owned()));
        let request = alice.http().post(format!("{}/api/v9/channels/{channel}/messages", server.url));
        alice.reply(request.header("authorization", alice.token.as_ref().unwrap()).multipart(form)).await.ok()
    };
    for name in ["page.html", "drawing.svg"] {
        let m = send(name, b"<script>alert(1)</script>").await;
        let a = &m["attachments"][0];
        assert_eq!((&m["content"], &a["description"], &a["size"]), (&json!("look"), &json!("alt"), &json!(25)));
        let r = alice.http().get(a["url"].as_str().unwrap()).send().await.unwrap();
        let header = |name: &str| r.headers()[name].to_str().unwrap().to_owned();
        assert!(header("content-disposition").starts_with("attachment"));
        assert_eq!(header("content-type"), "application/octet-stream");
        assert!(header("content-security-policy").contains("sandbox"));
    }
}

fn stored_files(server: &TestServer) -> usize {
    let dirs = std::fs::read_dir(server.dir.path().join("data/files")).unwrap().flatten();
    dirs.map(|d| std::fs::read_dir(d.path()).unwrap().count()).sum()
}

#[tokio::test]
async fn files_disappear_with_their_last_message() {
    let server = TestServer::start();
    let (alice, channel) = setup(&server).await;
    let files = json!({"files": [{"id": "0", "filename": "a.txt", "file_size": 2}]});
    let slot = alice.post(&format!("/channels/{channel}/attachments"), files).await.ok()["attachments"][0].clone();
    alice.http().put(slot["upload_url"].as_str().unwrap()).body("ok").send().await.unwrap();
    let messages = format!("/channels/{channel}/messages");
    let message = json!({"attachments": [{"uploaded_filename": slot["upload_filename"]}]});
    let first = alice.post(&messages, message).await.ok()["id"].as_str().unwrap().to_owned();
    let forward = json!({"message_reference": {"type": 1, "message_id": first, "channel_id": channel}});
    let copy = alice.post(&messages, forward).await.ok();
    let snapshot = &copy["message_snapshots"][0]["message"]["attachments"][0];

    let backup = server.dir.path().join("backup");
    server.admin.backup(&backup).unwrap();
    assert!(backup.join("turbocord.db").exists());

    alice.delete(&format!("{messages}/{first}")).await.ok();
    assert_eq!(stored_files(&server), 1, "still used by the forwarded copy");
    let r = alice.http().get(snapshot["url"].as_str().unwrap()).send().await.unwrap();
    assert_eq!(r.text().await.unwrap(), "ok");
    alice.delete(&format!("{messages}/{}", copy["id"].as_str().unwrap())).await.ok();
    assert_eq!(stored_files(&server), 0);
}

#[tokio::test]
async fn backups_are_whole_and_never_replace_the_data() {
    let server = TestServer::start();
    let (alice, channel) = setup(&server).await;
    send_file(&alice, &channel, "a.txt", b"precious".to_vec()).await;
    let data = server.dir.path().join("data");
    for bad in ["", ".", "files", "files/backup", "cache"] {
        assert!(server.admin.backup(&data.join(bad)).is_err(), "{bad:?}");
    }
    assert!(!data.join("files/backup").exists() && !data.join("files/files").exists());

    // As documented: a directory of its own beside the data.
    let backup = data.join("backup");
    server.admin.backup(&backup).unwrap();
    let copies = || {
        let dirs = std::fs::read_dir(backup.join("files")).unwrap().flatten();
        dirs.flat_map(|d| std::fs::read_dir(d.path()).unwrap().flatten()).map(|f| f.path()).collect::<Vec<_>>()
    };
    let [copy] = &copies()[..] else { panic!("{:?}", copies()) };
    // What a full disk and an interruption left before.
    std::fs::write(copy, b"prec").unwrap();
    std::fs::write(copy.with_extension("partial"), b"p").unwrap();
    std::fs::write(backup.join("turbocord.db.1700000000000"), b"p").unwrap();
    server.admin.backup(&backup).unwrap();
    assert_eq!(copies(), [copy.clone()]);
    assert_eq!(std::fs::read(copy).unwrap(), b"precious");
    let names = std::fs::read_dir(&backup).unwrap().flatten().map(|f| f.file_name());
    assert_eq!(names.filter(|n| n != "files" && n != "turbocord.db").count(), 0);
}

#[tokio::test]
async fn storage_is_limited() {
    let server = TestServer::with(|c| (c.limits.file_mb, c.limits.user_storage_mb) = (1, 2));
    let (alice, channel) = setup(&server).await;
    let reserve = async |size: u64| {
        let files = json!({"files": [{"id": "0", "filename": "a", "file_size": size}]});
        alice.post(&format!("/channels/{channel}/attachments"), files).await
    };
    reserve(2 << 20).await.denied(413, 40005);
    reserve(1 << 20).await.ok();
    reserve(1 << 20).await.ok();
    reserve(1).await.denied(400, 30061);
}

#[tokio::test]
async fn avatars_and_emojis_are_resized() {
    use base64::{Engine, prelude::BASE64_STANDARD};
    let server = TestServer::start();
    let (alice, _) = setup(&server).await;
    let picture = format!("data:image/png;base64,{}", BASE64_STANDARD.encode(png(200)));
    alice.patch("/users/@me", json!({"avatar": "data:image/png;base64,AAAA"})).await.denied(400, 50035);
    let avatar =
        alice.patch("/users/@me", json!({"avatar": picture})).await.ok()["avatar"].as_str().unwrap().to_owned();
    let fetch = async |path: String| alice.http().get(format!("{}{path}", server.url)).send().await.unwrap();
    for _ in 0..2 {
        let small = fetch(format!("/avatars/{}/{avatar}.png?size=32", alice.id)).await.bytes().await.unwrap();
        assert_eq!(image::load_from_memory(&small).unwrap().width(), 32);
    }
    assert_eq!(fetch(format!("/avatars/{}/..%2F..%2Fturbocord.png", alice.id)).await.status(), 404);

    let guild = alice.get("/users/@me/guilds").await.ok()[0]["id"].as_str().unwrap().to_owned();
    let mut gateway = alice.connect().await;
    let emoji = json!({"name": "party", "image": picture});
    let emoji = alice.post(&format!("/guilds/{guild}/emojis"), emoji).await.ok();
    assert_eq!(gateway.expect("GUILD_EMOJIS_UPDATE").await["emojis"][0]["name"], "party");
    let emoji = fetch(format!("/emojis/{}.webp?size=48", emoji["id"].as_str().unwrap())).await;
    assert_eq!(emoji.headers()["x-content-type-options"], "nosniff");

    alice.patch("/users/@me", json!({"avatar": Value::Null})).await.ok();
    assert_eq!(fetch(format!("/avatars/{}/{avatar}.png", alice.id)).await.status(), 404);
}
