//! What those who run a guild choose for it, and what members choose for themselves.

use crate::{administration::image, harness::*};
use reqwest::multipart::{Form, Part};
use serde_json::{Value, json};

fn id(v: &Value) -> String {
    v["id"].as_str().unwrap_or_else(|| panic!("no identifier: {v}")).to_owned()
}

#[tokio::test]
async fn settings_of_a_guild() {
    let server = TestServer::start();
    let (alice, bob) = (server.user("alice").await, server.user("bob").await);
    let (guild, channel) = alice.guild("Home").await;
    alice.invite(&channel, &bob).await;
    let at = format!("/guilds/{guild}");
    let read = alice.get(&at).await.ok();
    assert_eq!((&read["default_message_notifications"], &read["verification_level"]), (&json!(0), &json!(0)));
    bob.say(&channel, "hello").await;

    // Everyone without a role is too recent, those who were given one are trusted.
    let edited = alice.patch(&at, json!({"verification_level": 3, "default_message_notifications": 1})).await.ok();
    assert_eq!((&edited["default_message_notifications"], &edited["verification_level"]), (&json!(1), &json!(3)));
    let messages = format!("/channels/{channel}/messages");
    bob.post(&messages, json!({"content": "again"})).await.denied(403, 50009);
    let threads = format!("/channels/{channel}/threads");
    bob.post(&threads, json!({"name": "aside", "type": 11})).await.denied(403, 50009);
    alice.say(&channel, "the owner may").await;
    let role = id(&alice.post(&format!("{at}/roles"), json!({"name": "Known"})).await.ok());
    alice.put(&format!("{at}/members/{}/roles/{role}", bob.id), json!({})).await.ok();
    bob.say(&channel, "thanks").await;

    // This server verifies neither e-mail addresses nor phones.
    alice.patch(&at, json!({"verification_level": 1})).await.denied(400, 50035);
    alice.patch(&at, json!({"default_message_notifications": 3})).await.denied(400, 50035);
    bob.patch(&at, json!({"verification_level": 0})).await.denied(403, 50013);
}

#[tokio::test]
async fn icons_of_roles() {
    let server = TestServer::start();
    let (alice, bob) = (server.user("alice").await, server.user("bob").await);
    let (guild, channel) = alice.guild("Home").await;
    alice.invite(&channel, &bob).await;
    let roles = format!("/guilds/{guild}/roles");
    let role = alice.post(&roles, json!({"name": "Crew", "icon": image(9)})).await.ok();
    let hash = role["icon"].as_str().unwrap().to_owned();
    let address = format!("{}/role-icons/{}/{hash}.webp?size=16", server.url, id(&role));
    let status = async || alice.http().get(&address).send().await.unwrap().status();
    assert_eq!(status().await, 200);
    let one = format!("{roles}/{}", id(&role));
    // An emoji takes the place of the picture, and the other way round.
    let role = alice.patch(&one, json!({"unicode_emoji": "🛠️"})).await.ok();
    assert_eq!((&role["icon"], &role["unicode_emoji"]), (&json!(null), &json!("🛠️")));
    let address = address.replace("?size=16", "");
    assert_eq!(alice.http().get(&address).send().await.unwrap().status(), 404);
    let role = alice.patch(&one, json!({"icon": image(80)})).await.ok();
    assert_eq!(role["unicode_emoji"], json!(null));
    alice.patch(&one, json!({"unicode_emoji": "word"})).await.denied(400, 50035);
    bob.patch(&one, json!({"icon": image(1)})).await.denied(403, 50013);
    bob.post(&roles, json!({"icon": image(1)})).await.denied(403, 50013);
}

fn sticker(name: &str, file: Vec<u8>) -> Form {
    let file = Part::bytes(file).file_name("wave.png");
    Form::new().text("name", name.to_owned()).text("description", "").text("tags", "👋").part("file", file)
}

fn picture(side: u32) -> Vec<u8> {
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(side, side, image::Rgba([9, 9, 200, 90]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    png.into_inner()
}

#[tokio::test]
async fn stickers() {
    let server = TestServer::start();
    let (alice, bob) = (server.user("alice").await, server.user("bob").await);
    let (guild, channel) = alice.guild("Home").await;
    alice.invite(&channel, &bob).await;
    let mut b = bob.connect().await;
    let at = format!("/guilds/{guild}/stickers");
    let send = async |who: &Client, form: Form| {
        let request = who.http().post(format!("{}/api/v9{at}", server.url)).multipart(form);
        who.reply(request.header("authorization", who.token.as_ref().unwrap())).await
    };
    send(&bob, sticker("Wave", picture(40))).await.denied(403, 50013);
    send(&alice, sticker("Wave", b"<svg/>".to_vec())).await.denied(400, 50035);
    send(&alice, sticker("W", picture(40))).await.denied(400, 50035);
    let wave = send(&alice, sticker("Wave", picture(640))).await.ok();
    assert_eq!((&wave["format_type"], &wave["tags"]), (&json!(1), &json!("👋")));
    assert_eq!(b.expect("GUILD_STICKERS_UPDATE").await["stickers"][0]["name"], "Wave");
    let served = alice.http().get(format!("{}/stickers/{}.png", server.url, id(&wave))).send().await.unwrap();
    let served = image::load_from_memory(&served.bytes().await.unwrap()).unwrap();
    assert_eq!((served.width(), served.height()), (320, 320), "made smaller");

    let messages = format!("/channels/{channel}/messages");
    let said = bob.post(&messages, json!({"sticker_ids": [id(&wave)]})).await.ok();
    assert_eq!(said["sticker_items"], json!([{"id": id(&wave), "name": "Wave", "format_type": 1}]));
    // Elsewhere it takes a permission, and being where the sticker is.
    let (_, other) = bob.guild("Elsewhere").await;
    bob.post(&format!("/channels/{other}/messages"), json!({"sticker_ids": [id(&wave)]})).await.ok();
    let eve = server.user("eve").await;
    bob.invite(&other, &eve).await;
    let stolen = json!({"sticker_ids": [id(&wave)]});
    eve.post(&format!("/channels/{other}/messages"), stolen).await.denied(400, 50081);

    let one = format!("{at}/{}", id(&wave));
    assert_eq!(alice.patch(&one, json!({"name": "Hello"})).await.ok()["name"], "Hello");
    bob.delete(&one).await.denied(403, 50013);
    alice.delete(&one).await.ok();
    assert_eq!(alice.get(&at).await.ok(), json!([]));
    assert_eq!(bob.get(&messages).await.ok()[0]["sticker_items"][0]["name"], "Wave", "messages keep them");
    let log = alice.get(&format!("/guilds/{guild}/audit-logs")).await.ok().to_string();
    assert!([90, 91, 92].iter().all(|a| log.contains(&format!("\"action_type\":{a}"))), "{log}");
}

#[tokio::test]
async fn members_are_browsed_and_bans_searched() {
    let server = TestServer::start();
    let alice = server.user("alice").await;
    let (guild, channel) = alice.guild("Home").await;
    let mut people = Vec::new();
    for name in ["bob", "carol", "dave"] {
        let person = server.user(name).await;
        alice.invite(&channel, &person).await;
        people.push(person);
    }
    let role = id(&alice.post(&format!("/guilds/{guild}/roles"), json!({"name": "Crew"})).await.ok());
    let carol = &people[1];
    let member = format!("/guilds/{guild}/members/{}", carol.id);
    alice.patch(&member, json!({"nick": "Zed", "roles": [role]})).await.ok();
    let search = format!("/guilds/{guild}/members-search");
    let names = |page: &Value| -> Vec<String> {
        let all = page["members"].as_array().unwrap().iter();
        all.map(|m| m["member"]["user"]["username"].as_str().unwrap().to_owned()).collect()
    };
    let page = alice.post(&search, json!({"sort": 2, "limit": 2})).await.ok();
    assert_eq!((names(&page), &page["total_result_count"]), (vec!["alice".into(), "bob".into()], &json!(4)));
    let last = &page["members"][1]["member"];
    let joined = milliseconds(last["joined_at"].as_str().unwrap());
    let after = json!({"guild_joined_at": joined as u64, "user_id": last["user"]["id"]});
    let page = alice.post(&search, json!({"sort": 2, "after": after})).await.ok();
    assert_eq!(names(&page), ["carol", "dave"]);
    assert_eq!(names(&alice.post(&search, json!({"sort": 3})).await.ok()), ["dave", "carol", "bob", "alice"]);
    let find = |query: Value| json!({ "and_query": query });
    let by_name = find(json!({"usernames": {"or_query": ["ZE"]}}));
    assert_eq!(names(&alice.post(&search, by_name).await.ok()), ["carol"], "by nickname");
    for (nick, typed) in [("Élodie", ["Élodie", "élodie", "ELO"]), ("Marie-Hélène", ["helene", "HÉLÈNE", "élène"])]
    {
        alice.patch(&member, json!({"nick": nick})).await.ok();
        for typed in typed {
            let by_name = find(json!({"usernames": {"or_query": [typed]}}));
            assert_eq!(names(&alice.post(&search, by_name).await.ok()), ["carol"], "{typed} finds {nick}");
        }
    }
    alice.patch(&member, json!({"nick": "Élodie"})).await.ok();
    let start = |query: &str| format!("/guilds/{guild}/members/search?query={query}");
    assert_eq!(alice.get(&start("%C3%A9lo")).await.ok()[0]["user"]["username"], "carol", "as when mentioning");
    assert_eq!(alice.get(&start("lodie")).await.ok(), json!([]), "from the start only");
    assert_eq!(alice.get(&start("%25")).await.ok(), json!([]), "nothing stands for anything");
    people[1].patch("/users/@me", json!({"global_name": "Zoé Élan"})).await.ok();
    let by_role = find(json!({"roles": {"and_query": [role]}}));
    assert_eq!(names(&alice.post(&search, by_role).await.ok()), ["carol"]);
    people[0].post(&search, json!({})).await.denied(403, 50013);
    let counts = format!("/guilds/{guild}/roles/member-counts");
    assert_eq!(alice.get(&counts).await.ok(), json!({ (role.as_str()): 1 }));
    people[0].get(&counts).await.denied(403, 50013);

    for person in &people {
        alice.put(&format!("/guilds/{guild}/bans/{}", person.id), json!({"reason": "x"})).await.ok();
    }
    let bans = format!("/guilds/{guild}/bans");
    let page = alice.get(&format!("{bans}?limit=2")).await.ok();
    assert_eq!(page.as_array().unwrap().len(), 2);
    let next = alice.get(&format!("{bans}?after={}", page[1]["user"]["id"].as_str().unwrap())).await.ok();
    assert_eq!(next[0]["user"]["username"], "dave");
    let found = alice.get(&format!("{bans}/search?query=ARO")).await.ok();
    assert_eq!((found.as_array().unwrap().len(), &found[0]["user"]["username"]), (1, &json!("carol")));
    let found = alice.get(&format!("{bans}/search?query=%C3%A9lan")).await.ok();
    assert_eq!(found[0]["user"]["username"], "carol");
}

fn milliseconds(date: &str) -> i128 {
    let format = &time::format_description::well_known::Rfc3339;
    time::OffsetDateTime::parse(date, format).unwrap().unix_timestamp_nanos() / 1_000_000
}

#[tokio::test]
async fn the_directory_opens_listed_guilds() {
    let server = TestServer::start();
    let (alice, bob) = (server.user("alice").await, server.user("bob").await);
    let (guild, _) = alice.guild("Astronomy club").await;
    let joined = format!("/guilds/{guild}/members/@me");
    assert_eq!(bob.get("/discoverable-guilds").await.ok()["total"], 0);
    bob.put(&joined, json!({})).await.denied(404, 10004);
    let listed = alice.patch(&format!("/guilds/{guild}"), json!({"features": ["DISCOVERABLE", "OTHER"]})).await.ok();
    assert_eq!(listed["features"], json!(["DISCOVERABLE"]));
    let found = bob.get("/discoverable-guilds?query=astro").await.ok();
    assert_eq!((&found["total"], &found["guilds"][0]["approximate_member_count"]), (&json!(1), &json!(1)));
    assert_eq!(bob.get("/discoverable-guilds?query=cooking").await.ok()["total"], 0);
    alice.patch(&format!("/guilds/{guild}"), json!({"name": "Échecs"})).await.ok();
    assert_eq!(bob.get("/discoverable-guilds?query=%C3%A9checs").await.ok()["total"], 1);
    assert_eq!(bob.get("/discoverable-guilds?query=ECHECS").await.ok()["total"], 1);
    let mut b = bob.connect().await;
    assert_eq!(bob.put(&joined, json!({})).await.ok()["id"], guild);
    assert_eq!(b.expect("GUILD_CREATE").await["id"], guild);
}

#[tokio::test]
async fn what_new_threads_start_with() {
    let server = TestServer::start();
    let (alice, bob) = (server.user("alice").await, server.user("bob").await);
    let (guild, general) = alice.guild("Home").await;
    alice.invite(&general, &bob).await;
    let forum = json!({
        "name": "ideas", "type": 15, "available_tags": [{"name": "bug"}], "flags": 16, "default_sort_order": 1,
        "default_forum_layout": 2, "default_auto_archive_duration": 60, "default_thread_rate_limit_per_user": 30,
        "default_reaction_emoji": {"emoji_name": "👍", "emoji_id": null},
    });
    let forum = alice.post(&format!("/guilds/{guild}/channels"), forum).await.ok();
    assert_eq!((&forum["flags"], &forum["default_sort_order"]), (&json!(16), &json!(1)));
    assert_eq!(forum["default_reaction_emoji"]["emoji_name"], "👍");
    let posts = format!("/channels/{}/threads", id(&forum));
    let post = |tags: Value| json!({"name": "A post", "message": {"content": "hi"}, "applied_tags": tags});
    bob.post(&posts, post(json!([]))).await.denied(400, 50035);
    let made = bob.post(&posts, post(json!([forum["available_tags"][0]["id"]]))).await.ok();
    assert_eq!(
        (&made["thread_metadata"]["auto_archive_duration"], &made["rate_limit_per_user"]),
        (&json!(60), &json!(30))
    );
}

#[tokio::test]
async fn people_choose_who_reaches_them() {
    let server = TestServer::start();
    let (alice, bob) = (server.user("alice").await, server.user("bob").await);
    bob.patch("/users/@me/settings", json!({"default_guilds_restricted": true})).await.ok();
    let (guild, channel) = alice.guild("Home").await;
    alice.invite(&channel, &bob).await;
    let known = bob.get("/users/@me/settings").await.ok();
    assert_eq!(known["restricted_guilds"], json!([guild]), "from the start");
    let open = json!({"recipients": [bob.id]});
    alice.post("/users/@me/channels", open.clone()).await.denied(403, 50007);

    let ask = json!({"username": "bob"});
    let sources = |all, friends, guilds| json!({"friend_source_flags": {"all": all, "mutual_friends": friends, "mutual_guilds": guilds}});
    bob.patch("/users/@me/settings", sources(false, true, false)).await.ok();
    alice.post("/users/@me/relationships", ask.clone()).await.denied(400, 80000);
    bob.patch("/users/@me/settings", sources(false, false, true)).await.ok();
    alice.post("/users/@me/relationships", ask).await.ok();
    bob.put(&format!("/users/@me/relationships/{}", alice.id), json!({})).await.ok();
    // Friends are not concerned.
    alice.post("/users/@me/channels", open).await.ok();
}

#[tokio::test]
async fn an_invitation_to_the_server_also_opens_a_guild() {
    let server = TestServer::start();
    server.admin.add_user("alice", PASSWORD, true).unwrap();
    let (alice, bob) = (server.login("alice").await, server.user("bob").await);
    assert_eq!(alice.get("/users/@me").await.ok()["admin"], true);
    assert_eq!(bob.get("/users/@me").await.ok()["admin"], false);
    let (guild, _) = alice.guild("Home").await;
    bob.post("/instance/invites", json!({"guild_id": guild})).await.denied(403, 50013);
    let made = alice.post("/instance/invites", json!({"guild_id": guild, "max_uses": 2})).await.ok();
    let code = made["code"].as_str().unwrap();
    // Seen before having an account, used with one or by creating one.
    let shown = server.anonymous().get(&format!("/invites/{code}")).await.ok();
    assert_eq!((&shown["guild"]["name"], &shown["inviter"]), (&json!("Home"), &json!(null)));
    bob.post(&format!("/invites/{code}"), json!({})).await.ok();
    let new = json!({"username": "carol", "password": PASSWORD, "invite": code});
    server.anonymous().post("/auth/register", new).await.ok();
    let guild = bob.get(&format!("/guilds/{guild}")).await.ok();
    assert_eq!(guild["member_count"], 3);
    server.anonymous().get(&format!("/invites/{code}")).await.denied(404, 10006);
    // One that opens nothing says nothing.
    let plain = alice.post("/instance/invites", json!({})).await.ok();
    server.anonymous().get(&format!("/invites/{}", plain["code"].as_str().unwrap())).await.denied(404, 10006);
}
