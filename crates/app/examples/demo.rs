//! A server on this computer with people, channels and messages, to try the
//! application and to photograph it. See docs/DEVELOPMENT.md.
//!
//! ```sh
//! cargo run -p turbocord --example demo -- serve 3080 "Demo" [folder]
//! cargo run -p turbocord --example demo -- say 3080 amelie general "Hello!"
//! cargo run -p turbocord --example demo -- type 3080 omar general
//! cargo run -p turbocord --example demo -- talk 3080 lounge amelie omar kenji   # until Ctrl+C
//! cargo run -p turbocord --example demo -- call 3080 amelie         # calls loic, until Ctrl+C; or a group
//! cargo run -p turbocord --example demo -- answer 3080 amelie       # answers whoever calls her
//! cargo run -p turbocord --example demo -- talk 3080 lounge amelie:screen zoe:camera   # with something to see
//! cargo run -p turbocord --example demo -- bots 3090      # pretends to have applications
//! cargo run -p turbocord --example demo -- live 3085 3080 table   # the server of 3080, with a soundboard, and a stage
//! ```
//!
//! Every account has the password `turbocord`. The server slows down whoever logs
//! in too often, so `serve` also leaves the token of each person in a file, for
//! `say`, `type` and `TURBOCORD_DEV_LOGIN`. Nothing leaves the loopback.

#[path = "demo/bots.rs"]
mod bots;
#[path = "demo/manage.rs"]
mod manage;
#[path = "demo/people.rs"]
mod people;
#[path = "../../core/tests/calls/pretend.rs"]
mod pretend;
#[path = "demo/show.rs"]
mod show;
#[path = "demo/talk.rs"]
mod talk;

use anyhow::{Context, Result, bail};
use image::{ImageFormat, Rgb, RgbImage};
use serde_json::json;
use std::{
    collections::HashMap,
    io::Cursor,
    path::{Path, PathBuf},
};
use turbocord_core::{
    Snowflake,
    client::{
        AccountEdit, ChannelEdit, Endpoints, ForumPost, GuildEdit, ImageData, MemberEdit, MessageEdit, NewInvite,
        NewMessage, NewPoll, Rest, RestOptions, RoleEdit, ScheduledEventEdit, Token, Upload, UploadSource, auth,
    },
    clock,
};
use turbocord_model::{ChannelKind, Emoji, ForumTag, Overwrite, OverwriteKind, Permissions, PollMedia};
use turbocord_server::{Server, config::Config};

const PASSWORD: &str = "turbocord";
const PEOPLE: [(&str, &str); 7] = [
    ("loic", "Loïc"),
    ("amelie", "Amélie Dubois"),
    ("omar", "Omar"),
    ("kenji", "Kenji 健二"),
    ("zoe", "Zoé"),
    ("marie", "Marie-Hélène de la Tour-du-Pin"),
    ("pixel", "pixel_smith"),
];

#[tokio::main]
async fn main() -> Result<()> {
    turbocord_core::video::run_decoder();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["serve", port, name, ref folder @ ..] => serve(port.parse()?, name, folder.first().map(PathBuf::from)).await,
        ["bots", port] => {
            leave(&left(port, "tokens"), std::iter::once(format!("loic {}", bots::TOKEN)))?;
            bots::serve(port.parse()?).await
        }
        ["live", port, server, ref stages @ ..] => live(port, server, stages).await,
        ["say", port, person, channel, ref words @ ..] => {
            let rest = known(port, person).await?;
            let channel = find(&rest, channel).await?;
            rest.send_message(channel, &NewMessage::text(words.join(" "))).await?;
            Ok(())
        }
        ["type", port, person, channel] => {
            let rest = known(port, person).await?;
            Ok(rest.typing(find(&rest, channel).await?).await?)
        }
        ["talk", port, channel, ref people @ ..] if !people.is_empty() => talk::talk(port, channel, people).await,
        ["call", port, person, ref channel @ ..] => talk::call(port, person, channel.first().copied()).await,
        ["answer", port, person] => talk::answer(port, person).await,
        _ => bail!(
            "usage: demo serve PORT NAME [FOLDER] | bots PORT | live PORT SERVER [STAGE…] | say PORT PERSON CHANNEL TEXT | type PORT PERSON CHANNEL \
             | talk PORT CHANNEL PERSON… | call PORT PERSON [GROUP] | answer PORT PERSON, where a person may show \
             something: zoe:screen, zoe:camera, zoe:screen:camera"
        ),
    }
}

async fn connect(port: &str, token: Option<Token>) -> Result<Rest> {
    let endpoints = Endpoints::discover(&format!("http://127.0.0.1:{port}")).await?;
    Ok(Rest::new(endpoints, token, RestOptions::default())?)
}

async fn log_in(port: &str, person: &str) -> Result<(Rest, Token)> {
    let rest = connect(port, None).await?;
    let auth::Login::Token(token) = auth::login(&rest, person, PASSWORD).await? else {
        bail!("this account has a second factor");
    };
    rest.set_token(Some(token.clone()));
    Ok((rest, token))
}

/// Someone whose token was left by `serve`.
async fn known(port: &str, person: &str) -> Result<Rest> {
    let token = Token::new(&line(&left(port, "tokens"), person)?)?;
    connect(port, Some(token)).await
}

/// The channel of this name in the file left by `serve`, or an identifier.
async fn find(rest: &Rest, name: &str) -> Result<Snowflake> {
    if let Ok(id) = name.parse() {
        return Ok(id);
    }
    let port = rest.endpoints().api.port().context("no port")?;
    Ok(line(&left(&port.to_string(), "channels"), name)?.parse()?)
}

/// A file left by `serve`, with a name and a value on each line.
fn left(port: &str, what: &str) -> PathBuf {
    std::env::temp_dir().join(format!("turbocord-demo-{port}.{what}"))
}

fn line(file: &Path, name: &str) -> Result<String> {
    let lines = std::fs::read_to_string(file).context("is the demo server running?")?;
    let value = lines.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(' '));
    Ok(value.with_context(|| format!("nothing named {name}"))?.to_owned())
}

fn leave(file: &Path, lines: impl Iterator<Item = String>) -> Result<()> {
    Ok(std::fs::write(file, lines.collect::<Vec<_>>().join("\n"))?)
}

async fn serve(port: u16, name: &str, folder: Option<PathBuf>) -> Result<()> {
    let temporary = tempfile::tempdir()?;
    let data_dir = folder.unwrap_or_else(|| temporary.path().join("data"));
    let known = data_dir.exists();
    let mut config = Config { data_dir, bind: Some(([127, 0, 0, 1], port).into()), ..Default::default() };
    config.name = name.to_owned();
    let server = Server::bind(config)?;
    let admin = server.admin();
    println!("{} on {}", name, server.urls().http);
    let running = tokio::spawn(server.run(async { _ = tokio::signal::ctrl_c().await }));
    if !known {
        for (i, (person, _)) in PEOPLE.iter().enumerate() {
            admin.add_user(person, PASSWORD, i == 0)?;
        }
        let channels = seed(&port.to_string(), name).await?;
        leave(&left(&port.to_string(), "channels"), channels.iter().map(|(name, id)| format!("{name} {id}")))?;
        println!("invitation for a new account: {}", admin.invite(10, 0, None)?);
    }
    println!("ready: log in as {} with the password {PASSWORD}", PEOPLE.map(|p| p.0).join(", "));
    running.await?
}

/// Stands in front of the server of another port, with what only Discord has: the soundboard, and
/// stages, which are voice channels there. Log in there as on the other one.
async fn live(port: &str, server: &str, stages: &[&str]) -> Result<()> {
    std::fs::copy(left(server, "tokens"), left(port, "tokens")).context("is the demo server running?")?;
    std::fs::copy(left(server, "channels"), left(port, "channels"))?;
    let pretend = pretend::Pretend::start(server.parse()?, port.parse()?).await;
    let rest = known(server, "loic").await?;
    for stage in stages {
        pretend.stage(&find(&rest, stage).await?.to_string());
    }
    let named = |(i, (name, emoji)): (usize, (&str, &str))| json!({ "sound_id": (500 + i).to_string(), "name": name, "emoji_name": emoji, "volume": 1.0, "available": true });
    let here = [
        ("Horn of victory", "📯"),
        ("Coffee is ready", "☕"),
        ("Applause", "👏"),
        ("It works on my machine", "💻"),
        ("Bruh", "😐"),
    ];
    let sounds = here.into_iter().enumerate().map(named).collect();
    let theirs = json!([{ "sound_id": "600", "name": "From elsewhere", "emoji_name": "🛸", "volume": 1.0 }]);
    for (channel, sounds) in [("lounge", sounds), ("elsewhere", theirs)] {
        let guild = rest.channel(find(&rest, channel).await?).await?.guild_id.context("not a server")?;
        pretend.sounds(&guild.to_string(), sounds);
    }
    println!("ready on http://127.0.0.1:{}", pretend.port);
    tokio::signal::ctrl_c().await?;
    Ok(())
}

/// A landscape, different for each seed.
fn picture(seed: u32, width: u32, height: u32) -> Vec<u8> {
    let hue = |h: f32, l: f32| {
        [0.0, 0.33, 0.67]
            .map(|shift| ((l + 0.32 * (std::f32::consts::TAU * (h + shift)).cos()).clamp(0.0, 1.0) * 255.0) as u8)
    };
    let base = (seed as f32 * 0.618).fract();
    let drawn = RgbImage::from_fn(width, height, |x, y| {
        let (u, v) = (x as f32 / width as f32, y as f32 / height as f32);
        let hill = |k: f32| 0.35 + 0.18 * k + 0.07 * (u * (5.0 + 2.0 * k) + k + seed as f32).sin();
        let sun = ((u - 0.7) * width as f32 / height as f32).hypot(v - 0.2) < 0.09;
        Rgb(match () {
            () if v > hill(2.0) => hue(base + 0.4, 0.25),
            () if v > hill(1.0) => hue(base + 0.35, 0.38),
            () if v > hill(0.0) => hue(base + 0.3, 0.5),
            () if sun => [255, 240, 200],
            () => hue(base, 0.68 - v * 0.3),
        })
    });
    let mut bytes = Cursor::new(Vec::new());
    drawn.write_to(&mut bytes, ImageFormat::Png).expect("writing to memory");
    bytes.into_inner()
}

fn file(name: &str, bytes: Vec<u8>) -> Upload {
    Upload { source: UploadSource::Memory(bytes.into()), filename: name.to_owned(), description: None, voice: None }
}

fn unicode(emoji: &str) -> Emoji {
    Emoji { name: Some(emoji.to_owned()), ..Default::default() }
}

async fn seed(port: &str, server: &str) -> Result<HashMap<String, Snowflake>> {
    let mut people = HashMap::new();
    let mut ids = HashMap::new();
    let mut tokens = Vec::new();
    for (i, (person, name)) in PEOPLE.iter().enumerate() {
        let (rest, token) = log_in(port, person).await?;
        tokens.push(format!("{person} {}", token.expose()));
        // One person keeps their initials.
        let avatar = (*person != "pixel").then(|| ImageData::new(&picture(i as u32 + 1, 256, 256))).transpose()?;
        let edit =
            AccountEdit { global_name: Some(Some((*name).to_owned())), avatar: avatar.map(Some), ..Default::default() };
        let (user, _) = rest.edit_account(&edit).await?;
        ids.insert(*person, user.id);
        people.insert(*person, rest);
    }
    leave(&left(port, "tokens"), tokens.into_iter())?;
    let loic = &people["loic"];
    let mut channels = HashMap::new();

    let guild = loic.create_guild("Rust France", Some(ImageData::new(&picture(20, 256, 256))?)).await?;
    let general = guild.system_channel_id.context("a guild starts with a channel")?;
    channels.insert("general".to_owned(), general);
    let code = loic.create_invite(general, &NewInvite::default()).await?.code;
    for person in PEOPLE.iter().skip(1) {
        people[person.0].accept_invite(&code, None).await?;
    }
    let role = |name: &str, color, hoist, permissions| RoleEdit {
        name: Some(name.to_owned()),
        color: Some(color),
        hoist: Some(hoist),
        permissions: Some(permissions),
        ..Default::default()
    };
    let moderation = Permissions::MANAGE_MESSAGES | Permissions::KICK_MEMBERS | Permissions::MANAGE_CHANNELS;
    let moderators = loic.create_role(guild.id, &role("Moderators", 0xE91E63, true, moderation)).await?;
    let helpers = loic.create_role(guild.id, &role("Helpers", 0x2ECC71, true, Permissions::empty())).await?;
    let golden = loic.create_role(guild.id, &role("Golden", 0xF1C40F, false, Permissions::empty())).await?;
    for (person, roles) in [
        ("loic", vec![golden.id]),
        ("amelie", vec![moderators.id]),
        ("omar", vec![helpers.id]),
        ("kenji", vec![golden.id]),
    ] {
        let edit = MemberEdit { roles: Some(roles), ..Default::default() };
        loic.edit_member(guild.id, ids[person], &edit).await?;
    }

    let topic =
        "Everything about the language, in **French** or English. Be kind, and use threads for long discussions.";
    loic.edit_channel(general, &ChannelEdit { topic: Some(Some(topic.into())), ..Default::default() }).await?;
    let make =
        async |name: &str, kind: ChannelKind, parent: Option<Snowflake>, edit: ChannelEdit| -> Result<Snowflake> {
            let edit = ChannelEdit { name: Some(name.to_owned()), kind: Some(kind), parent_id: Some(parent), ..edit };
            Ok(loic.create_channel(guild.id, &edit).await?.id)
        };
    let plain = ChannelEdit::default;
    let text = make("Project", ChannelKind::Category, None, plain()).await?;
    let releases = make("releases", ChannelKind::Announcement, Some(text), plain()).await?;
    let design = make("design-discussions-with-a-long-name", ChannelKind::Text, Some(text), plain()).await?;
    let hidden = Overwrite {
        id: guild.id,
        kind: OverwriteKind::Role,
        allow: Permissions::empty(),
        deny: Permissions::VIEW_CHANNEL,
    };
    make(
        "staff",
        ChannelKind::Text,
        Some(text),
        ChannelEdit { permission_overwrites: Some(vec![hidden]), ..Default::default() },
    )
    .await?;
    let tag = |name: &str| ForumTag { name: name.to_owned(), ..Default::default() };
    let forum_edit =
        ChannelEdit { available_tags: Some(vec![tag("Bug"), tag("Question"), tag("Solved")]), ..Default::default() };
    let forum = make("help", ChannelKind::Forum, Some(text), forum_edit).await?;
    let fun = make("Off topic", ChannelKind::Category, None, plain()).await?;
    let slow = ChannelEdit { rate_limit_per_user: Some(30), ..Default::default() };
    let slow = make("slow-channel", ChannelKind::Text, Some(fun), slow).await?;
    let closed = Overwrite { deny: Permissions::SEND_MESSAGES, ..hidden };
    let rules = ChannelEdit { permission_overwrites: Some(vec![closed]), ..Default::default() };
    let rules = make("rules", ChannelKind::Text, Some(fun), rules).await?;
    let history = make("history", ChannelKind::Text, Some(fun), plain()).await?;
    // A guild starts with a voice channel too: the others go with it, below everything else.
    let first = loic.channels(guild.id).await?;
    let lounge = first.iter().find(|c| c.kind == ChannelKind::Voice).context("no voice channel")?;
    let (lounge, voice) = (lounge.id, lounge.parent_id.context("alone")?);
    loic.edit_channel(lounge, &ChannelEdit { name: Some("Lounge".into()), ..Default::default() }).await?;
    loic.edit_channel(voice, &ChannelEdit { position: Some(100), ..Default::default() }).await?;
    let small = ChannelEdit { user_limit: Some(3), ..Default::default() };
    let small = make("Small table", ChannelKind::Voice, Some(voice), small).await?;
    let shut = Overwrite { deny: Permissions::CONNECT, ..hidden };
    let shut = ChannelEdit { permission_overwrites: Some(vec![shut]), ..Default::default() };
    let shut = make("Moderators only", ChannelKind::Voice, Some(voice), shut).await?;
    channels.extend([
        ("lounge".into(), lounge),
        ("table".into(), small),
        ("closed".into(), shut),
        ("releases".into(), releases),
        ("design".into(), design),
        ("slow".into(), slow),
        ("rules".into(), rules),
        ("history".into(), history),
        ("help".into(), forum),
    ]);

    // ---- Conversations ----
    let say = async |person: &str, channel, content: &str| -> Result<Snowflake> {
        Ok(people[person].send_message(channel, &NewMessage::text(content)).await?.id)
    };
    say("loic", rules, "1. Be kind.\n2. No spam.\n3. Write *something* useful.").await?;
    for i in 1..=130 {
        let person = PEOPLE[(i / 3) % PEOPLE.len()].0;
        say(person, history, &format!("Message number {i} of the history, to scroll through.")).await?;
    }
    let hello =
        say("amelie", general, "Hello everyone, the new build is out! Please read the notes in <#1> before updating.")
            .await?;
    let edit = MessageEdit {
        content: Some(format!(
            "Hello everyone, the new build is out! Please read the notes in <#{releases}> before updating."
        )),
        ..Default::default()
    };
    people["amelie"].edit_message(general, hello, &edit).await?;
    for (person, emoji) in [("omar", "👍"), ("kenji", "👍"), ("loic", "👍"), ("zoe", "🎉"), ("omar", "🎉")] {
        people[person].react(general, hello, &unicode(emoji)).await?;
    }
    say("amelie", general, "It weighs `12 MB`, starts in ~~two seconds~~ **no time**, and idles at _nothing_.").await?;
    let reply = NewMessage::text("Great work! The secret is ||not using a browser||.").reply_to(general, hello, true);
    people["omar"].send_message(general, &reply).await?;
    say(
        "kenji",
        general,
        "Here is the function:\n```rust\n/// Fits `size` in `max`, never enlarging it.\nfn fitted(size: Size, max: f32) -> Size {\n    let scale = (max / size.width).min(1.0); // keep the ratio\n    Size { width: size.width * scale, height: size.height * scale }\n}\n```\n> Quotes keep their **style**\n> on several lines",
    )
    .await?;
    let photos = [
        file("hills.png", picture(3, 960, 640)),
        file("SPOILER_end.png", picture(8, 960, 640)),
        file("dunes.png", picture(5, 960, 640)),
    ];
    people["zoe"].send_files(general, &NewMessage::text("Photos from yesterday"), &photos, None).await?;
    let log = file("build-log.txt", b"all good\n".repeat(900));
    people["loic"].send_files(general, &NewMessage::text("and the log, for the curious"), &[log], None).await?;
    let mut poll = NewMessage::text("");
    let answer = |text: &str, emoji: &str| PollMedia { text: Some(text.into()), emoji: Some(unicode(emoji)) };
    poll.poll = Some(NewPoll {
        question: "When do we meet?".into(),
        answers: vec![answer("Friday", "🍕"), answer("Saturday, after the conference", "🎤"), answer("Sunday", "😴")],
        duration: 24,
        allow_multiselect: false,
    });
    let poll = people["amelie"].send_message(general, &poll).await?.id;
    for (person, choice) in [("omar", 1), ("kenji", 2), ("zoe", 2), ("marie", 3)] {
        people[person].vote(general, poll, &[choice]).await?;
    }
    let thread = people["amelie"].create_thread_from(general, hello, "Release 0.2 feedback", None).await?.id;
    say("omar", thread, "The new sidebar is lovely.").await?;
    say("zoe", thread, "Agreed! Could the icons be a bit larger?").await?;
    channels.insert("feedback".into(), thread);
    loic.pin(general, hello).await?;
    say("zoe", general, "🎉🎉 😀").await?;
    say(
        "marie",
        general,
        &format!("<@{}> could you look at https://www.rust-lang.org when you have a minute?", ids["loic"]),
    )
    .await?;
    say(
        "omar",
        releases,
        "# Version 0.2\nTabs, themes and *four densities*.\n- faster start\n- lighter memory\n1. update\n2. enjoy",
    )
    .await?;
    say("amelie", design, "What about a denser list for small screens?").await?;
    for (title, text, tag) in [
        ("The build fails on Windows", "The linker says it cannot find a library. What am I missing?", 0),
        ("How do I change the font?", "I would like a larger one.", 1),
    ] {
        let known = loic.channel(forum).await?.available_tags;
        let post = ForumPost {
            name: title.into(),
            applied_tags: known.get(tag).map(|t| t.id).into_iter().collect(),
            message: NewMessage::text(text),
            ..Default::default()
        };
        people["zoe"].create_post(forum, &post, &[], None).await?;
    }

    // ---- Other guilds, friends and private messages ----
    for (i, name) in ["Material Design", "Photo club", "Game night"].into_iter().enumerate() {
        let icon = (i > 0).then(|| ImageData::new(&picture(30 + i as u32, 256, 256))).transpose()?;
        let other = people["amelie"].create_guild(name, icon).await?;
        let first = other.system_channel_id.context("a guild starts with a channel")?;
        let code = people["amelie"].create_invite(first, &NewInvite::default()).await?.code;
        loic.accept_invite(&code, None).await?;
        channels.insert("elsewhere".into(), first);
        say("amelie", first, &format!("Welcome to {name}, on {server}!")).await?;
    }
    for person in ["amelie", "omar", "kenji"] {
        loic.request_friend(person).await?;
        people[person].add_friend(ids["loic"]).await?;
    }
    people["zoe"].request_friend("loic").await?;
    let direct = people["amelie"].open_dm(&[ids["loic"]]).await?.id;
    channels.insert("dm".into(), direct);
    say("amelie", direct, "Are you coming tonight?").await?;
    say("loic", direct, "Of course. Eight o’clock?").await?;
    say("amelie", direct, "Perfect 🙂").await?;
    let group = loic.open_dm(&[ids["omar"], ids["kenji"], ids["amelie"]]).await?.id;
    channels.insert("group".into(), group);
    say("kenji", group, "Shall we play on Saturday?").await?;
    for (i, name) in ["hills", "dunes", "ferris_party"].into_iter().enumerate() {
        loic.create_emoji(guild.id, name, &ImageData::new(&picture(40 + i as u32, 128, 128))?).await?;
    }
    loic.edit_guild(
        guild.id,
        &GuildEdit {
            description: Some(Some("The French Rust community".into())),
            banner: Some(Some(ImageData::new(&picture(21, 960, 540))?)),
            features: Some(vec!["DISCOVERABLE".into()]),
            ..Default::default()
        },
    )
    .await?;
    administer(loic, &people["amelie"], guild.id, (general, releases), ids["pixel"]).await?;
    let invite = loic.create_invite(general, &NewInvite { max_age: Some(0), ..Default::default() }).await?.code;
    let elsewhere = "https://chat.example.org/invite/abcdef";
    say("kenji", design, &format!("Join us! {}/invite/{invite}\nOr there: {elsewhere}", address(loic))).await?;
    Ok(channels)
}

fn address(rest: &Rest) -> String {
    rest.endpoints().api.origin().ascii_serialization()
}

/// Something in each page of the settings of the guild.
async fn administer(
    owner: &Rest,
    moderator: &Rest,
    guild: Snowflake,
    (general, releases): (Snowflake, Snowflake),
    quiet: Snowflake,
) -> Result<()> {
    for (i, name) in ["ferris", "ship_it", "compile_error"].into_iter().enumerate() {
        owner.create_emoji(guild, name, &ImageData::new(&picture(40 + i as u32, 96, 96))?).await?;
    }
    let sticker = file("hills.png", picture(50, 320, 320));
    owner.create_sticker(guild, "Quiet hills", "Hills under the sun", "🌄", &sticker).await?;
    for (i, name) in ["Release bot", "Continuous integration"].into_iter().enumerate() {
        let avatar = ImageData::new(&picture(60 + i as u32, 128, 128))?;
        owner.create_webhook(if i == 0 { releases } else { general }, name, Some(avatar)).await?;
    }
    let (hour, now) = (3_600_000, clock::now_ms());
    let event = |name: &str, place: &str, start: u64| ScheduledEventEdit {
        name: Some(name.to_owned()),
        location: Some(place.to_owned()),
        entity_type: Some(3),
        scheduled_start_time: Some(clock::to_iso(now + start)),
        scheduled_end_time: Some(Some(clock::to_iso(now + start + 3 * hour))),
        ..Default::default()
    };
    let mut meeting = event("Monthly meeting", "12 rue des Lilas, Lyon", 72 * hour);
    meeting.description = Some(Some("Three short talks, then pizza. Bring a friend!".into()));
    meeting.image = Some(Some(ImageData::new(&picture(70, 880, 352))?));
    let meeting = owner.create_scheduled_event(guild, &meeting).await?;
    moderator.follow_scheduled_event(guild, meeting.id, true).await?;
    owner.create_scheduled_event(guild, &event("Online workshop", "https://meet.example.org", 200 * hour)).await?;
    owner.edit_member(guild, quiet, &MemberEdit { nick: Some(Some("px".into())), ..Default::default() }).await?;
    Ok(())
}
