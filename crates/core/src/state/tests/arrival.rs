//! Newcomers: rules to accept, questions to answer.

use super::*;
use crate::devtools::{Reason, explain_permissions};
use turbocord_model::{JoinRequest, JoinStatus};

const TALK: Permissions = Permissions::SEND_MESSAGES;

/// A guild with rules and questions, which we joined at `joined`.
fn newcomer(joined: u64, member: Value) -> World {
    let mut ready = ready();
    ready["guilds"][0]["properties"]["features"] = json!(["GUILD_ONBOARDING", "MEMBER_VERIFICATION_GATE_ENABLED"]);
    ready["guilds"][0]["joined_at"] = to_iso(joined).into();
    let own = &mut ready["merged_members"][0][0];
    for (key, value) in member.as_object().unwrap() {
        own[key] = value.clone();
    }
    World::with(server(), ready)
}

#[test]
fn nothing_is_possible_before_accepting_the_rules() {
    let mut world = newcomer(START, json!({ "pending": true }));
    world.open(GENERAL, vec![]);
    let (guild, general) = (key(GUILD), key(GENERAL));
    assert_eq!(world.state.waiting(guild), Some(Waiting::Rules));
    let held = world.state.permissions(general);
    assert_eq!(held, Permissions::VIEW_CHANNEL | Permissions::READ_MESSAGE_HISTORY);
    let explained = explain_permissions(&world.state, general, Snowflake(ME));
    let send = explained.iter().find(|e| e.name == "SEND_MESSAGES").unwrap();
    assert_eq!((send.held, &send.reason), (false, &Reason::Pending));

    // Lists that do not say it change nothing.
    world.receive(
        "GUILD_MEMBER_UPDATE",
        json!({ "guild_id": GUILD.to_string(), "roles": ["21"], "user": { "id": ME.to_string(), "username": "loic" } }),
    );
    assert_eq!(world.state.waiting(guild), Some(Waiting::Rules));

    world.receive("GUILD_MEMBER_UPDATE", json!({ "guild_id": GUILD.to_string(), "roles": ["21"], "pending": false, "user": { "id": ME.to_string(), "username": "loic" } }));
    assert_eq!(world.state.waiting(guild), None);
    assert!(world.state.permissions(general).contains(TALK));
    assert!(world.fx.changes.contains(&Change::Messages(general)), "the message field opens");
}

#[test]
fn moderators_may_have_to_agree() {
    let mut world = newcomer(START, json!({ "pending": true }));
    let guild = key(GUILD);
    let event = |user: u64, status: &str| {
        json!({ "guild_id": GUILD.to_string(), "status": status,
            "request": { "user_id": user.to_string(), "application_status": status, "rejection_reason": "Too odd" } })
    };
    world.receive("GUILD_JOIN_REQUEST_CREATE", event(ME, "SUBMITTED"));
    assert_eq!(world.state.waiting(guild), Some(Waiting::Moderators));
    world.receive("GUILD_JOIN_REQUEST_UPDATE", event(FRIEND, "APPROVED"));
    assert_eq!(world.state.waiting(guild), Some(Waiting::Moderators), "that is someone else");
    world.receive("GUILD_JOIN_REQUEST_UPDATE", event(ME, "REJECTED"));
    assert_eq!(world.state.waiting(guild), Some(Waiting::Refused(Some("Too odd".into()))));
    world.receive("GUILD_JOIN_REQUEST_DELETE", json!({ "guild_id": GUILD.to_string(), "user_id": ME.to_string() }));
    assert_eq!(world.state.waiting(guild), Some(Waiting::Rules));

    // The answer to our request is enough, whether an event follows or not.
    let approved = JoinRequest { application_status: JoinStatus::Approved, ..Default::default() };
    world.state.join_request(ONE, Snowflake(GUILD), Some(approved), &mut world.fx);
    assert_eq!(world.state.waiting(guild), None);
    assert!(world.state.permissions(key(GENERAL)).contains(TALK));
}

#[test]
fn a_request_under_way_is_known_from_the_start() {
    let mut ready = ready();
    ready["merged_members"][0][0]["pending"] = true.into();
    ready["guild_join_requests"] = json!([{ "guild_id": GUILD.to_string(), "application_status": "SUBMITTED" }]);
    let world = World::with(server(), ready);
    assert_eq!(world.state.waiting(key(GUILD)), Some(Waiting::Moderators));
}

#[test]
fn administrators_have_nothing_to_accept() {
    let mut world = newcomer(START, json!({ "pending": true, "roles": [MOD.to_string()] }));
    let role =
        json!({ "id": MOD.to_string(), "name": "mod", "permissions": Permissions::ADMINISTRATOR, "position": 5 });
    world.receive("GUILD_ROLE_UPDATE", json!({ "guild_id": GUILD.to_string(), "role": role }));
    assert_eq!(world.state.waiting(key(GUILD)), None);
    assert!(world.state.permissions(key(GENERAL)).contains(TALK));
}

#[test]
fn only_newcomers_are_asked_questions() {
    let now = crate::clock::now_ms();
    let asked = |joined, member| newcomer(joined, member).state.is_arriving(key(GUILD));
    assert!(asked(now, json!({ "flags": 0 })));
    assert!(asked(START, json!({ "flags": 8 })), "began long ago, and never finished");
    assert!(!asked(START, json!({ "flags": 0 })), "was there before the questions");
    assert!(!asked(now, json!({ "flags": 10 })), "answered already");
    assert!(!asked(now, json!({})), "this server does not know of it");
    let mut world = newcomer(now, json!({ "flags": 0 }));
    world.state.onboarded(key(GUILD), &mut world.fx);
    assert!(!world.state.is_arriving(key(GUILD)));
}

#[test]
fn settings_are_told_what_to_read_again() {
    let mut world = World::new();
    world.receive("AUTO_MODERATION_RULE_UPDATE", json!({ "id": "5", "guild_id": GUILD.to_string() }));
    assert_eq!(world.fx.changes, [Change::AutoMod(key(GUILD))].into());
    world.receive("GUILD_INTEGRATIONS_UPDATE", json!({ "guild_id": GUILD.to_string() }));
    assert_eq!(world.fx.changes, [Change::Integrations(key(GUILD))].into());
}
