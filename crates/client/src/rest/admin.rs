//! AutoMod, onboarding, rules to accept, integrations, templates, the invitation that a guild
//! chose, and its figures. Most self-hosted servers lack these routes.

use super::{ImageData, Rest, answer, edit, encode};
use crate::Result;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use turbocord_model::{
    AutoModRule, CommandPermission, CommandPermissions, FormField, Guild, GuildTemplate, Integration, JoinRequest,
    MemberVerification, Onboarding, OnboardingPrompt, RuleAction, RuleMetadata, RuleTrigger, Snowflake, VanityUrl,
};

edit! {
    /// Creates a rule or changes it. Lists are replaced as a whole.
    AutoModRuleEdit {
        name: String,
        event_type: u8,
        /// Chosen once for all.
        trigger_type: RuleTrigger,
        trigger_metadata: RuleMetadata,
        actions: Vec<RuleAction>,
        enabled: bool,
        exempt_roles: Vec<Snowflake>,
        exempt_channels: Vec<Snowflake>,
    }

    OnboardingEdit {
        /// New ones have an identifier too, see [`Snowflake::from_timestamp_ms`]: the server
        /// gives them another.
        #[serde(serialize_with = "prompts")]
        prompts: Vec<OnboardingPrompt>,
        default_channel_ids: Vec<Snowflake>,
        enabled: bool,
        mode: u8,
    }

    VerificationEdit {
        enabled: bool,
        form_fields: Vec<FormField>,
        description: Option<String>,
    }

    TemplateEdit {
        name: String,
        description: Option<String>,
    }
}

/// What we answer to the questions of a guild, all at once.
#[derive(Clone, PartialEq, Debug, Default, Serialize)]
pub struct OnboardingAnswers {
    #[serde(rename = "onboarding_responses")]
    pub options: Vec<Snowflake>,
    /// When each was seen, in Unix milliseconds: what comes later is shown as new.
    #[serde(rename = "onboarding_prompts_seen")]
    pub prompts_seen: BTreeMap<Snowflake, u64>,
    #[serde(rename = "onboarding_responses_seen")]
    pub options_seen: BTreeMap<Snowflake, u64>,
}

answer! {
    /// What the ordinary description of a guild says of its size.
    GuildFigures {
        approximate_member_count: Option<u64>,
        /// Those who are not offline.
        approximate_presence_count: Option<u64>,
        max_members: Option<u64>,
        premium_tier: u8,
        premium_subscription_count: Option<u32>,
    }
}

/// The emoji of an option is read as an object, and written as three fields.
fn prompts<S: serde::Serializer>(prompts: &Option<Vec<OnboardingPrompt>>, s: S) -> Result<S::Ok, S::Error> {
    let mut body = json!(prompts);
    let options = body.as_array_mut().into_iter().flatten().filter_map(|p| p["options"].as_array_mut()).flatten();
    for option in options {
        let emoji = option.as_object_mut().and_then(|o| o.remove("emoji")).unwrap_or_default();
        option["emoji_id"] = emoji["id"].clone();
        option["emoji_name"] = emoji["name"].clone();
        option["emoji_animated"] = emoji["animated"].as_bool().unwrap_or(false).into();
    }
    body.serialize(s)
}

impl Rest {
    // ---- AutoMod ----

    pub async fn automod_rules(&self, guild: Snowflake) -> Result<Vec<AutoModRule>> {
        self.get(format!("/guilds/{guild}/auto-moderation/rules")).receive("rules").await
    }

    pub async fn create_automod_rule(&self, guild: Snowflake, rule: &AutoModRuleEdit) -> Result<AutoModRule> {
        self.post(format!("/guilds/{guild}/auto-moderation/rules")).json(rule).receive("rule").await
    }

    pub async fn edit_automod_rule(
        &self,
        guild: Snowflake,
        rule: Snowflake,
        edit: &AutoModRuleEdit,
    ) -> Result<AutoModRule> {
        self.patch(format!("/guilds/{guild}/auto-moderation/rules/{rule}")).json(edit).receive("rule").await
    }

    pub async fn delete_automod_rule(&self, guild: Snowflake, rule: Snowflake) -> Result<()> {
        self.delete(format!("/guilds/{guild}/auto-moderation/rules/{rule}")).done().await
    }

    // ---- Newcomers ----

    /// With our own answers.
    pub async fn onboarding(&self, guild: Snowflake) -> Result<Onboarding> {
        self.get(format!("/guilds/{guild}/onboarding")).receive("onboarding").await
    }

    pub async fn edit_onboarding(&self, guild: Snowflake, edit: &OnboardingEdit) -> Result<Onboarding> {
        self.put(format!("/guilds/{guild}/onboarding")).json(edit).receive("onboarding").await
    }

    /// `first` the first time, on arrival.
    pub async fn answer_onboarding(&self, guild: Snowflake, answers: &OnboardingAnswers, first: bool) -> Result<()> {
        let path = format!("/guilds/{guild}/onboarding-responses");
        if first { self.post(path) } else { self.put(path) }.json(answers).done().await
    }

    /// The rules to accept, and the other questions asked before one may write.
    pub async fn member_verification(&self, guild: Snowflake) -> Result<MemberVerification> {
        self.get(format!("/guilds/{guild}/member-verification")).query("with_guild", false).receive("rules").await
    }

    pub async fn edit_member_verification(
        &self,
        guild: Snowflake,
        edit: &VerificationEdit,
    ) -> Result<MemberVerification> {
        self.patch(format!("/guilds/{guild}/member-verification")).json(edit).receive("rules").await
    }

    /// Sends the form back, every field of it, with a `response` in those filled.
    pub async fn accept_rules(&self, guild: Snowflake, form: &MemberVerification) -> Result<JoinRequest> {
        let body = json!({ "version": form.version, "form_fields": form.form_fields });
        self.put(format!("/guilds/{guild}/requests/@me")).json(&body).receive("request").await
    }

    // ---- Integrations ----

    /// 50 at most.
    pub async fn integrations(&self, guild: Snowflake) -> Result<Vec<Integration>> {
        self.get(format!("/guilds/{guild}/integrations")).receive("integrations").await
    }

    /// Also takes its bot and its webhooks away.
    pub async fn delete_integration(&self, guild: Snowflake, integration: &str) -> Result<()> {
        self.delete(format!("/guilds/{guild}/integrations/{}", encode(integration))).done().await
    }

    /// Only what was changed: the other commands follow those of the application, or their author.
    pub async fn command_permissions(
        &self,
        guild: Snowflake,
        application: Snowflake,
    ) -> Result<Vec<CommandPermissions>> {
        let path = format!("/applications/{application}/guilds/{guild}/commands/permissions");
        self.get(path).receive("permissions").await
    }

    /// Replaces them all. `command` is the application itself for what applies to all of its commands.
    pub async fn edit_command_permissions(
        &self,
        guild: Snowflake,
        application: Snowflake,
        command: Snowflake,
        permissions: &[CommandPermission],
    ) -> Result<CommandPermissions> {
        let path = format!("/applications/{application}/guilds/{guild}/commands/{command}/permissions");
        self.put(path).json(&json!({ "permissions": permissions })).receive("permissions").await
    }

    // ---- Templates ----

    /// One at most, today.
    pub async fn guild_templates(&self, guild: Snowflake) -> Result<Vec<GuildTemplate>> {
        self.get(format!("/guilds/{guild}/templates")).receive("templates").await
    }

    pub async fn create_template(&self, guild: Snowflake, template: &TemplateEdit) -> Result<GuildTemplate> {
        self.post(format!("/guilds/{guild}/templates")).json(template).receive("template").await
    }

    pub async fn edit_template(&self, guild: Snowflake, code: &str, edit: &TemplateEdit) -> Result<GuildTemplate> {
        self.patch(format!("/guilds/{guild}/templates/{}", encode(code))).json(edit).receive("template").await
    }

    /// Copies the guild again, as it is now.
    pub async fn sync_template(&self, guild: Snowflake, code: &str) -> Result<GuildTemplate> {
        self.put(format!("/guilds/{guild}/templates/{}", encode(code))).receive("template").await
    }

    pub async fn delete_template(&self, guild: Snowflake, code: &str) -> Result<()> {
        self.delete(format!("/guilds/{guild}/templates/{}", encode(code))).done().await
    }

    /// Looks at a template before using it.
    pub async fn template(&self, code: &str) -> Result<GuildTemplate> {
        self.get(format!("/guilds/templates/{}", encode(code))).receive("template").await
    }

    /// Creates a guild that looks like the one of the template.
    pub async fn use_template(&self, code: &str, name: &str, icon: Option<ImageData>) -> Result<Guild> {
        let body = json!({ "name": name, "icon": icon });
        self.post(format!("/guilds/templates/{}", encode(code))).json(&body).receive("guild").await
    }

    // ---- The rest ----

    /// Only for a guild that may have one.
    pub async fn vanity_url(&self, guild: Snowflake) -> Result<VanityUrl> {
        self.get(format!("/guilds/{guild}/vanity-url")).receive("address").await
    }

    /// `None` gives it up. Often answers [`crate::Error::MfaRequired`] first.
    pub async fn set_vanity_url(&self, guild: Snowflake, code: Option<&str>) -> Result<VanityUrl> {
        let body: Value = json!({ "code": code });
        self.patch(format!("/guilds/{guild}/vanity-url")).json(&body).receive("address").await
    }

    pub async fn guild_figures(&self, guild: Snowflake) -> Result<GuildFigures> {
        self.get(format!("/guilds/{guild}")).query("with_counts", true).receive("figures").await
    }
}
