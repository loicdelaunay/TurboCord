//! Statuses of voice channels, the soundboard and stages.

use super::*;
use turbocord_model::SoundboardSound;

const STAGE: u64 = 16;
const ELSEWHERE: u64 = 61;

/// The usual guild with a stage and some sounds, another guild, and what `@everyone` may do.
fn world(official: bool, allowed: Permissions, plan: u8) -> World {
    let mut ready = ready();
    ready["user"]["premium_type"] = json!(plan);
    // Everybody may write statuses unless told otherwise: here, only when `allowed` says so.
    let usual = Permissions::DEFAULT_EVERYONE - Permissions::SET_VOICE_CHANNEL_STATUS;
    let everyone = (usual | allowed).bits().to_string();
    let guild = &mut ready["guilds"][0];
    guild["roles"][0]["permissions"] = json!(everyone);
    guild["channels"].as_array_mut().unwrap().push(json!({ "id": STAGE.to_string(), "type": 13, "name": "Town hall" }));
    guild["soundboard_sounds"] = json!([{ "sound_id": "500", "name": "Horn", "volume": 0.5 }]);
    guild["stage_instances"] = json!([{ "id": "1", "channel_id": STAGE.to_string(), "topic": "News" }]);
    ready["guilds"][1] = json!({ "id": ELSEWHERE.to_string(), "properties": { "name": "Other" } });
    let endpoints = if official { Endpoints::discord() } else { server() };
    let mut world = World::with(endpoints, ready);
    world.state.saved.tabs.navigate(Location::Channel(key(LOUNGE)));
    world
}

fn join(world: &mut World, channel: u64, user: u64, extra: Value) {
    let mut state = json!({ "guild_id": GUILD.to_string(), "channel_id": channel.to_string(), "user_id": user.to_string(),
        "session_id": "s", "member": { "user": { "id": user.to_string(), "username": format!("user{user}") }, "roles": [] } });
    for (name, value) in extra.as_object().unwrap() {
        state[name] = value.clone();
    }
    world.receive("VOICE_STATE_UPDATE", state);
}

fn call(world: &mut World, channel: u64) {
    world.state.call = Some(Call {
        channel: key(channel),
        guild: Some(key(GUILD)),
        status: CallStatus::Connected,
        since: None,
        encrypted: None,
        code: None,
        people: Default::default(),
        speaking: false,
    });
}

#[test]
fn statuses_follow_their_channel() {
    let mut w = world(false, Permissions::SET_VOICE_CHANNEL_STATUS, 0);
    let status = |w: &World| w.state.voice_status(key(LOUNGE)).map(str::to_owned);
    assert_eq!(status(&w), None);
    let told = |status: Value| json!({ "id": LOUNGE.to_string(), "guild_id": GUILD.to_string(), "status": status });
    w.receive("VOICE_CHANNEL_STATUS_UPDATE", told(json!("Chess")));
    assert_eq!(status(&w).as_deref(), Some("Chess"));
    assert!(w.fx.changes.contains(&Change::Channels(key(GUILD))));
    // A change of the channel says nothing of it.
    w.receive(
        "CHANNEL_UPDATE",
        json!({ "id": LOUNGE.to_string(), "guild_id": GUILD.to_string(), "type": 2, "name": "L" }),
    );
    assert_eq!(status(&w).as_deref(), Some("Chess"));
    w.receive("VOICE_CHANNEL_STATUS_UPDATE", told(Value::Null));
    assert_eq!(status(&w), None);
    // Those of a whole guild: who is not named has none.
    w.receive("VOICE_CHANNEL_STATUS_UPDATE", told(json!("Go")));
    w.receive("CHANNEL_INFO", json!({ "guild_id": GUILD.to_string(), "channels": [] }));
    assert_eq!(status(&w), None);
    w.receive("CHANNEL_STATUSES", json!({ "guild_id": GUILD.to_string(), "channels": [told(json!("Chess"))] }));
    assert_eq!(status(&w).as_deref(), Some("Chess"));
}

#[test]
fn writing_a_status_takes_more_from_outside() {
    let mut w = world(true, Permissions::SET_VOICE_CHANNEL_STATUS, 0);
    assert!(!w.state.may_set_status(key(LOUNGE)));
    join(&mut w, LOUNGE, ME, json!({}));
    assert!(w.state.may_set_status(key(LOUNGE)));
    assert!(!w.state.may_set_status(key(GENERAL)) && !w.state.may_set_status(key(STAGE)));
    let w = world(true, Permissions::SET_VOICE_CHANNEL_STATUS | Permissions::MANAGE_CHANNELS, 0);
    assert!(w.state.may_set_status(key(LOUNGE)));
    // As both documentations say: managing the channel is not enough.
    let mut w = world(true, Permissions::MANAGE_CHANNELS, 0);
    join(&mut w, LOUNGE, ME, json!({}));
    assert!(!w.state.may_set_status(key(LOUNGE)));
}

#[test]
fn a_soundboard_needs_a_call_where_one_is_heard() {
    let mut w = world(true, Permissions::USE_SOUNDBOARD, 0);
    assert_eq!(w.state.soundboard_refused(), Some(NoSoundboard::Absent), "no call");
    join(&mut w, LOUNGE, ME, json!({}));
    call(&mut w, LOUNGE);
    assert_eq!(w.state.soundboard_refused(), None);
    w.state.saved.deafened = true;
    assert_eq!(w.state.soundboard_refused(), Some(NoSoundboard::Deafened));
    w.state.saved.deafened = false;
    join(&mut w, LOUNGE, ME, json!({ "mute": true }));
    assert_eq!(w.state.soundboard_refused(), Some(NoSoundboard::Silenced));
    call(&mut w, STAGE);
    assert_eq!(w.state.soundboard_refused(), Some(NoSoundboard::Absent), "stages have none");

    let mut w = world(true, Permissions::empty(), 0);
    join(&mut w, LOUNGE, ME, json!({}));
    call(&mut w, LOUNGE);
    assert_eq!(w.state.soundboard_refused(), Some(NoSoundboard::Forbidden));

    // A server without any sound has no soundboard.
    let mut ready = ready();
    ready["guilds"][0]["roles"][0]["permissions"] = json!(Permissions::all().bits().to_string());
    let mut w = World::with(server(), ready);
    call(&mut w, LOUNGE);
    assert_eq!(w.state.soundboard_refused(), Some(NoSoundboard::Absent));
    w.state.instance_mut(ONE).unwrap().sounds = Some(Vec::new());
    assert_eq!(w.state.soundboard_refused(), Some(NoSoundboard::Absent));
}

#[test]
fn sounds_of_other_guilds_take_a_permission_and_a_subscription() {
    let sound = |guild: Option<u64>, available| SoundboardSound {
        sound_id: Snowflake(1),
        guild_id: guild.map(Snowflake),
        available,
        ..Default::default()
    };
    let locked = |w: &World, guild| w.state.sound_locked(key(LOUNGE), &sound(guild, None));
    let w = world(true, Permissions::USE_EXTERNAL_SOUNDS, 0);
    assert_eq!((locked(&w, None), locked(&w, Some(GUILD))), (None, None));
    assert_eq!(locked(&w, Some(ELSEWHERE)), Some(Locked::Nitro));
    assert_eq!(w.state.sound_locked(key(LOUNGE), &sound(None, Some(false))), Some(Locked::Unavailable));
    assert_eq!(locked(&world(true, Permissions::USE_EXTERNAL_SOUNDS, 3), Some(ELSEWHERE)), Some(Locked::Nitro));
    assert_eq!(locked(&world(true, Permissions::USE_EXTERNAL_SOUNDS, 2), Some(ELSEWHERE)), None);
    assert_eq!(locked(&world(true, Permissions::empty(), 2), Some(ELSEWHERE)), Some(Locked::Permission));
    // Nobody pays anything elsewhere.
    assert_eq!(locked(&world(false, Permissions::USE_EXTERNAL_SOUNDS, 0), Some(ELSEWHERE)), None);
}

#[test]
fn sounds_come_change_and_go() {
    let mut w = world(true, Permissions::empty(), 0);
    let names = |w: &World| {
        let guild = w.state.guild(key(GUILD)).unwrap();
        guild.info.soundboard_sounds.iter().map(|s| s.name.clone()).collect::<Vec<_>>()
    };
    assert_eq!(w.state.sound(key(500)).unwrap().guild_id, Some(Snowflake(GUILD)), "even where it is not said");
    let sound = |id: &str, name: &str| json!({ "sound_id": id, "name": name, "guild_id": GUILD.to_string() });
    w.receive("GUILD_SOUNDBOARD_SOUND_CREATE", sound("501", "Duck"));
    w.receive("GUILD_SOUNDBOARD_SOUND_UPDATE", sound("500", "Big horn"));
    assert_eq!(names(&w), ["Big horn", "Duck"]);
    // Few events say them: nothing said is not none.
    w.receive("GUILD_UPDATE", json!({ "id": GUILD.to_string(), "name": "Renamed" }));
    assert_eq!(names(&w).len(), 2);
    assert_eq!(w.state.stage(key(STAGE)).unwrap().topic.as_deref(), Some("News"));
    w.receive("GUILD_SOUNDBOARD_SOUND_DELETE", json!({ "sound_id": "500", "guild_id": GUILD.to_string() }));
    let some = json!([{ "sound_id": "502", "name": "New" }]);
    w.receive("GUILD_SOUNDBOARD_SOUNDS_UPDATE", json!({ "guild_id": GUILD.to_string(), "soundboard_sounds": some }));
    assert_eq!(names(&w), ["Duck", "New"]);
    w.receive("SOUNDBOARD_SOUNDS", json!({ "guild_id": GUILD.to_string(), "soundboard_sounds": some }));
    assert_eq!(names(&w), ["New"]);
    assert!(w.fx.changes.contains(&Change::Guild(key(GUILD))));
}

#[test]
fn people_of_a_stage_have_their_part() {
    let mut w = world(true, Permissions::REQUEST_TO_SPEAK, 0);
    let at = |second: u32| json!({ "suppress": true, "request_to_speak_timestamp": format!("2027-01-01T10:00:{second:02}.000000+00:00") });
    join(&mut w, STAGE, 401, json!({}));
    join(&mut w, STAGE, 402, at(30));
    join(&mut w, STAGE, 403, at(5));
    join(&mut w, STAGE, 404, json!({ "suppress": true }));
    join(&mut w, STAGE, 405, json!({ "request_to_speak_timestamp": "2027-01-01T10:00:00.000000+00:00" }));
    join(&mut w, LOUNGE, 406, json!({}));
    let stage = w.state.stage(key(STAGE)).unwrap();
    let ids = |ids: &[u64]| ids.iter().copied().map(Snowflake).collect::<Vec<_>>();
    assert_eq!(stage.speakers, ids(&[401]));
    assert_eq!(stage.asking, ids(&[403, 402]), "the first who asked comes first");
    assert_eq!(stage.audience, ids(&[405, 404]), "an invitation is no answer");
    assert_eq!((stage.part, stage.moderator, stage.may_ask), (None, false, true));

    join(&mut w, STAGE, ME, json!({ "suppress": true }));
    assert_eq!(w.state.stage(key(STAGE)).unwrap().part, Some(Part::Audience));
    call(&mut w, STAGE);
    assert_eq!(w.state.sharing_refused(), Some(VideoEnd::Forbidden), "only who speaks shows something");
    join(&mut w, STAGE, ME, json!({}));
    assert_eq!(w.state.sharing_refused(), None);

    w.receive(
        "STAGE_INSTANCE_UPDATE",
        json!({ "id": "1", "guild_id": GUILD.to_string(), "channel_id": STAGE.to_string(), "topic": "Other" }),
    );
    assert_eq!(w.state.stage(key(STAGE)).unwrap().topic.as_deref(), Some("Other"));
    w.receive(
        "STAGE_INSTANCE_DELETE",
        json!({ "id": "1", "guild_id": GUILD.to_string(), "channel_id": STAGE.to_string() }),
    );
    assert_eq!(w.state.stage(key(STAGE)).unwrap().topic, None);
    assert!(w.state.stage(key(LOUNGE)).is_none() && w.state.call_refused(key(STAGE)).is_none());
    let moderates = Permissions::MANAGE_CHANNELS | Permissions::MUTE_MEMBERS | Permissions::MOVE_MEMBERS;
    assert!(world(true, moderates, 0).state.stage(key(STAGE)).unwrap().moderator);
    assert!(!world(true, Permissions::MUTE_MEMBERS, 0).state.stage(key(STAGE)).unwrap().moderator);
}
