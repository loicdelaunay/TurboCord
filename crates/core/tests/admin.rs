//! Arriving in a guild of one server, while the other has the same identifiers.

mod common;

use common::*;
use serde_json::json;
use turbocord_core::{Snowflake, client::OnboardingAnswers, state::Waiting};
use turbocord_model::{FormField, JoinStatus, MemberVerification};

#[tokio::test]
async fn newcomers_answer_the_server_that_asks() {
    let (red, blue) = (Server::start("red").await, Server::start("blue").await);
    let app = App::plain().await;
    let (r, b) = (app.join(&red).await, app.join(&blue).await);
    let (ours, other) = (key(r, GUILD), key(b, GUILD));
    for server in [&red, &blue] {
        // Owned by someone else: an owner has nothing to accept.
        server.dispatch(
            "GUILD_UPDATE",
            json!({ "id": GUILD.to_string(), "name": "x", "owner_id": ANA.to_string(), "features": ["GUILD_ONBOARDING"] }),
        );
        let me = json!({ "id": ME.to_string(), "username": "loic" });
        let member = json!({ "guild_id": GUILD.to_string(), "user": me, "roles": [], "pending": true, "flags": 8 });
        server.dispatch("GUILD_MEMBER_UPDATE", member);
    }
    app.until(|c| c.read(|s| [ours, other].iter().all(|g| s.waiting(*g) == Some(Waiting::Rules)))).await;
    assert!(app.core.read(|s| s.is_arriving(ours)));

    let rules = FormField { response: Some(true.into()), required: true, ..Default::default() };
    let form = MemberVerification { form_fields: vec![rules], ..Default::default() };
    let request = app.core.accept_rules(ours, form).await.unwrap();
    assert_eq!(request.application_status, JoinStatus::Approved);
    assert_eq!(app.core.read(|s| (s.waiting(ours), s.waiting(other))), (None, Some(Waiting::Rules)));

    let answers = OnboardingAnswers { options: vec![Snowflake(5)], ..Default::default() };
    app.core.answer_onboarding(ours, answers.clone()).await.unwrap();
    assert!(!app.core.read(|s| s.is_arriving(ours)));
    app.core.answer_onboarding(ours, answers).await.unwrap();
    let path = format!("/guilds/{GUILD}/onboarding-responses");
    assert_eq!((red.count(&format!("POST {path}")), red.count(&format!("PUT {path}"))), (1, 1), "then it changes");
    assert_eq!(blue.count("PUT /guilds") + blue.count("POST /guilds"), 0);
}
