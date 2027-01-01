//! What administers a guild, as the requests leave.

mod common;

use common::*;
use serde_json::json;
use turbocord_client::*;
use turbocord_model::*;

const G: Snowflake = Snowflake(7);

#[tokio::test]
async fn rules_of_automod() {
    let mock = Mock::new(|seen, _| match seen.method.as_str() {
        "GET" => answer(200, json!([{ "id": "1", "trigger_type": 3, "enabled": true }])),
        "DELETE" => answer(204, ""),
        _ => answer(200, json!({ "id": "2", "name": "Words", "trigger_type": 1 })),
    })
    .await;
    let rest = mock.rest();
    assert_eq!(rest.automod_rules(G).await.unwrap()[0].trigger_type, RuleTrigger::Spam);
    let metadata = RuleMetadata { keyword_filter: Some(vec!["cat*".into()]), ..Default::default() };
    let action = RuleAction {
        kind: RuleActionKind::Alert,
        metadata: ActionMetadata { channel_id: Some(Snowflake(5)), ..Default::default() },
    };
    let rule = AutoModRuleEdit {
        name: Some("Words".into()),
        event_type: Some(1),
        trigger_type: Some(RuleTrigger::Keyword),
        trigger_metadata: Some(metadata),
        actions: Some(vec![action]),
        ..Default::default()
    };
    assert_eq!(rest.create_automod_rule(G, &rule).await.unwrap().id, Snowflake(2));
    let off = AutoModRuleEdit { enabled: Some(false), ..Default::default() };
    rest.edit_automod_rule(G, Snowflake(2), &off).await.unwrap();
    rest.delete_automod_rule(G, Snowflake(2)).await.unwrap();
    let seen = mock.seen();
    let lines: Vec<_> = seen.iter().map(Seen::line).collect();
    assert_eq!(
        lines,
        [
            "GET /api/v9/guilds/7/auto-moderation/rules",
            "POST /api/v9/guilds/7/auto-moderation/rules",
            "PATCH /api/v9/guilds/7/auto-moderation/rules/2",
            "DELETE /api/v9/guilds/7/auto-moderation/rules/2",
        ]
    );
    assert_eq!(
        seen[1].json(),
        json!({ "name": "Words", "event_type": 1, "trigger_type": 1, "trigger_metadata": { "keyword_filter": ["cat*"] },
            "actions": [{ "type": 2, "metadata": { "channel_id": "5" } }] })
    );
    assert_eq!(seen[2].json(), json!({ "enabled": false }), "nothing else changes");
}

#[tokio::test]
async fn questions_are_written_otherwise_than_read() {
    let wire = json!({ "guild_id": "7", "enabled": true, "mode": 1, "prompts": [{ "id": "1", "title": "What?", "options": [
        { "id": "2", "title": "Chat", "emoji": { "id": "9", "name": "chat", "animated": true }, "role_ids": ["3"] },
        { "id": "4", "title": "Play", "emoji": null },
    ] }] });
    let mock = Mock::new(move |seen, _| match seen.path.ends_with("responses") {
        true => answer(204, ""),
        false => answer(200, &wire),
    })
    .await;
    let rest = mock.rest();
    let known = rest.onboarding(G).await.unwrap();
    let edit = OnboardingEdit { prompts: Some(known.prompts), mode: Some(0), ..Default::default() };
    rest.edit_onboarding(G, &edit).await.unwrap();
    let answers = OnboardingAnswers {
        options: vec![Snowflake(2)],
        prompts_seen: [(Snowflake(1), 5)].into(),
        options_seen: [(Snowflake(2), 5)].into(),
    };
    rest.answer_onboarding(G, &answers, true).await.unwrap();
    rest.answer_onboarding(G, &answers, false).await.unwrap();
    let seen = mock.seen();
    let sent = seen[1].json();
    let options = &sent["prompts"][0]["options"];
    assert_eq!(options[0]["emoji"], json!(null));
    assert_eq!((&options[0]["emoji_id"], &options[0]["emoji_name"]), (&json!("9"), &json!("chat")));
    assert_eq!(options[0]["emoji_animated"], true);
    assert_eq!((&options[1]["emoji_id"], &options[1]["emoji_animated"]), (&json!(null), &json!(false)));
    assert!(sent.get("enabled").is_none());
    assert_eq!(seen[2].line(), "POST /api/v9/guilds/7/onboarding-responses");
    assert_eq!(seen[3].line(), "PUT /api/v9/guilds/7/onboarding-responses");
    assert_eq!(
        seen[2].json(),
        json!({ "onboarding_responses": ["2"], "onboarding_prompts_seen": { "1": 5 }, "onboarding_responses_seen": { "2": 5 } })
    );
}

#[tokio::test]
async fn rules_are_accepted_with_their_version() {
    let mock = Mock::new(|seen, _| match seen.method.as_str() {
        "PUT" => answer(201, json!({ "application_status": "APPROVED", "guild_id": "7" })),
        _ => answer(
            200,
            json!({ "version": "2026-12-21T16:08:17+00:00", "description": null,
                "form_fields": [{ "field_type": "TERMS", "label": "Rules", "values": ["Be kind"], "required": true, "automations": null }] }),
        ),
    })
    .await;
    let rest = mock.rest();
    let mut form = rest.member_verification(G).await.unwrap();
    form.form_fields[0].response = Some(true.into());
    let request = rest.accept_rules(G, &form).await.unwrap();
    assert_eq!(request.application_status, JoinStatus::Approved);
    rest.edit_member_verification(G, &VerificationEdit { enabled: Some(false), ..Default::default() }).await.unwrap();
    let seen = mock.seen();
    assert_eq!(seen[0].line(), "GET /api/v9/guilds/7/member-verification?with_guild=false");
    assert_eq!(seen[1].line(), "PUT /api/v9/guilds/7/requests/@me");
    assert_eq!(
        seen[1].json(),
        json!({ "version": "2026-12-21T16:08:17+00:00", "form_fields": [{ "field_type": "TERMS", "label": "Rules",
            "description": null, "values": ["Be kind"], "required": true, "automations": null, "response": true }] })
    );
    assert_eq!((seen[2].method.as_str(), seen[2].json()), ("PATCH", json!({ "enabled": false })));
}

#[tokio::test]
async fn integrations_and_their_commands() {
    let mock = Mock::new(|seen, _| match (seen.method.as_str(), seen.path.contains("permissions")) {
        ("DELETE", _) => answer(204, ""),
        ("PUT", _) => answer(200, json!({ "id": "8", "application_id": "8", "permissions": [] })),
        (_, true) => {
            answer(200, json!([{ "id": "8", "permissions": [{ "id": "7", "type": 1, "permission": false }] }]))
        }
        _ => answer(200, json!([{ "id": "1", "name": "Helper", "type": "discord", "application": { "id": "8" } }])),
    })
    .await;
    let rest = mock.rest();
    let found = rest.integrations(G).await.unwrap();
    let application = found[0].application.as_ref().unwrap().id;
    let known = rest.command_permissions(G, application).await.unwrap();
    assert_eq!(known[0].permissions[0], CommandPermission { id: G, kind: CommandTarget::Role, permission: false });
    rest.edit_command_permissions(G, application, application, &known[0].permissions).await.unwrap();
    rest.delete_integration(G, &found[0].id).await.unwrap();
    let seen = mock.seen();
    assert_eq!(seen[1].line(), "GET /api/v9/applications/8/guilds/7/commands/permissions");
    assert_eq!(seen[2].line(), "PUT /api/v9/applications/8/guilds/7/commands/8/permissions");
    assert_eq!(seen[2].json(), json!({ "permissions": [{ "id": "7", "type": 1, "permission": false }] }));
    assert_eq!(seen[3].line(), "DELETE /api/v9/guilds/7/integrations/1");
}

#[tokio::test]
async fn templates_and_addresses() {
    let mock = Mock::new(|seen, _| match seen.path.as_str() {
        p if p.ends_with("vanity-url") => answer(200, json!({ "code": "rust", "uses": 12 })),
        p if p.contains("with_counts") => {
            answer(200, json!({ "id": "7", "approximate_member_count": 120, "premium_tier": 1, "premium_subscription_count": null }))
        }
        p if p.ends_with("/guilds/7/templates") && seen.method == "GET" => answer(200, json!([{ "code": "abc" }])),
        "/api/v9/guilds/templates/abc" if seen.method == "POST" => answer(201, json!({ "id": "70", "name": "New" })),
        _ => answer(200, json!({ "code": "abc", "name": "Mine", "is_dirty": true })),
    })
    .await;
    let rest = mock.rest();
    assert_eq!(rest.guild_templates(G).await.unwrap()[0].code, "abc");
    let edit = TemplateEdit { name: Some("Mine".into()), description: Some(None) };
    assert!(rest.create_template(G, &edit).await.unwrap().is_dirty);
    rest.edit_template(G, "abc", &edit).await.unwrap();
    rest.sync_template(G, "abc").await.unwrap();
    rest.delete_template(G, "abc").await.unwrap();
    rest.template("abc").await.unwrap();
    assert_eq!(rest.use_template("abc", "New", None).await.unwrap().id, Snowflake(70));
    assert_eq!(rest.vanity_url(G).await.unwrap(), VanityUrl { code: Some("rust".into()), uses: 12 });
    rest.set_vanity_url(G, None).await.unwrap();
    let figures = rest.guild_figures(G).await.unwrap();
    assert_eq!((figures.approximate_member_count, figures.approximate_presence_count), (Some(120), None));
    let seen = mock.seen();
    let lines: Vec<_> = seen.iter().map(Seen::line).collect();
    assert_eq!(
        lines[1..],
        [
            "POST /api/v9/guilds/7/templates",
            "PATCH /api/v9/guilds/7/templates/abc",
            "PUT /api/v9/guilds/7/templates/abc",
            "DELETE /api/v9/guilds/7/templates/abc",
            "GET /api/v9/guilds/templates/abc",
            "POST /api/v9/guilds/templates/abc",
            "GET /api/v9/guilds/7/vanity-url",
            "PATCH /api/v9/guilds/7/vanity-url",
            "GET /api/v9/guilds/7?with_counts=true",
        ]
    );
    assert_eq!(seen[1].json(), json!({ "name": "Mine", "description": null }));
    assert_eq!(seen[8].json(), json!({ "code": null }));
}
