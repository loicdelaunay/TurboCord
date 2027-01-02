//! What administers a guild and lets newcomers in: AutoMod, onboarding, rules to accept,
//! integrations, templates. What is edited and sent back keeps the fields it does not know.
//! **(U)** marks what is only known from unofficial documentation.

use crate::{Emoji, Snowflake, User};
use entity::{int_enum, null_default};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

use crate::entity;

/// Fields of a newer protocol, to give back as they came.
pub type Others = Map<String, Value>;

// ---- AutoMod ----------------------------------------------------------------

int_enum! {
    /// What a rule looks for.
    RuleTrigger {
        Keyword = 1, Spam = 3, Preset = 4, Mentions = 5, Profile = 6,
        /// What breaks the rules of the guild (U).
        Policy = 7,
    } default Keyword
}

int_enum! {
    RuleActionKind {
        Block = 1,
        /// Repeats the message in a channel.
        Alert = 2,
        Timeout = 3,
        /// Nothing is possible for this member any more, until a moderator decides.
        Quarantine = 4,
    } default Block
}

impl RuleTrigger {
    /// Those a person can choose.
    pub const ALL: [Self; 5] = [Self::Keyword, Self::Profile, Self::Mentions, Self::Spam, Self::Preset];

    /// How many rules of this kind a guild may have.
    pub const fn max(self) -> usize {
        if matches!(self, Self::Keyword) { 6 } else { 1 }
    }

    /// 1 when someone writes, 2 when someone joins or changes their profile.
    pub const fn event(self) -> u8 {
        if matches!(self, Self::Profile) { 2 } else { 1 }
    }

    pub const fn has_words(self) -> bool {
        matches!(self, Self::Keyword | Self::Profile)
    }

    /// How many exceptions, or `None` when there are none.
    pub const fn max_allowed(self) -> Option<usize> {
        match self {
            Self::Keyword | Self::Profile => Some(100),
            Self::Preset => Some(1000),
            _ => None,
        }
    }

    /// Whether a channel can be left out.
    pub const fn has_channels(self) -> bool {
        !matches!(self, Self::Profile)
    }

    pub const fn allows(self, action: RuleActionKind) -> bool {
        match action {
            RuleActionKind::Block => !matches!(self, Self::Profile | Self::Policy),
            RuleActionKind::Alert => true,
            RuleActionKind::Timeout => matches!(self, Self::Keyword | Self::Mentions),
            RuleActionKind::Quarantine => matches!(self, Self::Profile),
            RuleActionKind::Unknown(_) => false,
        }
    }
}

/// What a rule accepts, in characters or in entries.
pub mod rule_limits {
    pub const WORDS: usize = 1000;
    pub const WORD: usize = 60;
    pub const PATTERNS: usize = 10;
    pub const PATTERN: usize = 260;
    pub const MENTIONS: u32 = 50;
    pub const ROLES: usize = 20;
    pub const CHANNELS: usize = 50;
    pub const MESSAGE: usize = 150;
    /// In seconds: four weeks.
    pub const TIMEOUT: u32 = 2_419_200;
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RuleMetadata {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keyword_filter: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub regex_patterns: Option<Vec<String>>,
    /// 1 swearing, 2 sexual content, 3 slurs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presets: Option<Vec<u8>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_list: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mention_total_limit: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mention_raid_protection_enabled: Option<bool>,
    #[serde(flatten)]
    pub others: Others,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ActionMetadata {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<Snowflake>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<u32>,
    /// What the author of a blocked message is told.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_message: Option<String>,
    #[serde(flatten)]
    pub others: Others,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RuleAction {
    #[serde(rename = "type")]
    pub kind: RuleActionKind,
    #[serde(deserialize_with = "null_default")]
    pub metadata: ActionMetadata,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoModRule {
    pub id: Snowflake,
    pub guild_id: Snowflake,
    pub name: String,
    pub creator_id: Option<Snowflake>,
    pub event_type: u8,
    pub trigger_type: RuleTrigger,
    #[serde(deserialize_with = "null_default")]
    pub trigger_metadata: RuleMetadata,
    #[serde(deserialize_with = "null_default")]
    pub actions: Vec<RuleAction>,
    pub enabled: bool,
    #[serde(deserialize_with = "null_default")]
    pub exempt_roles: Vec<Snowflake>,
    #[serde(deserialize_with = "null_default")]
    pub exempt_channels: Vec<Snowflake>,
}

// ---- Onboarding ---------------------------------------------------------------

/// The questions asked to newcomers.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Onboarding {
    pub guild_id: Snowflake,
    #[serde(deserialize_with = "null_default")]
    pub prompts: Vec<OnboardingPrompt>,
    /// The channels everyone follows from the start.
    #[serde(deserialize_with = "null_default")]
    pub default_channel_ids: Vec<Snowflake>,
    pub enabled: bool,
    /// Too few channels are open to everyone for it to start (U).
    #[serde(deserialize_with = "null_default")]
    pub below_requirements: bool,
    /// What counts for that: 0 the default channels, 1 those of the questions too.
    pub mode: u8,
    /// The options we chose (U).
    #[serde(deserialize_with = "null_default")]
    pub responses: Vec<Snowflake>,
    /// When we saw each question, in Unix milliseconds (U).
    #[serde(deserialize_with = "null_default")]
    pub onboarding_prompts_seen: BTreeMap<Snowflake, u64>,
    #[serde(deserialize_with = "null_default")]
    pub onboarding_responses_seen: BTreeMap<Snowflake, u64>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OnboardingPrompt {
    pub id: Snowflake,
    /// 0 for buttons, 1 for a list that opens.
    #[serde(rename = "type")]
    pub kind: u8,
    pub title: String,
    #[serde(deserialize_with = "null_default")]
    pub options: Vec<OnboardingOption>,
    pub single_select: bool,
    pub required: bool,
    /// Asked on arrival, and not only in "Channels & Roles".
    pub in_onboarding: bool,
    #[serde(flatten)]
    pub others: Others,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OnboardingOption {
    pub id: Snowflake,
    pub title: String,
    pub description: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub channel_ids: Vec<Snowflake>,
    #[serde(deserialize_with = "null_default")]
    pub role_ids: Vec<Snowflake>,
    pub emoji: Option<Emoji>,
    #[serde(flatten)]
    pub others: Others,
}

// ---- Rules to accept --------------------------------------------------------------

/// What is asked before a newcomer may write (U).
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MemberVerification {
    /// When it was last changed, to send back with the answers.
    pub version: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub form_fields: Vec<FormField>,
    /// What the guild is about.
    pub description: Option<String>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FormField {
    pub field_type: FormFieldKind,
    pub label: String,
    pub description: Option<String>,
    pub required: bool,
    /// The rules, one by one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choices: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    /// `true` for the rules, the position of a choice, or a text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response: Option<Value>,
    #[serde(flatten)]
    pub others: Others,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub enum FormFieldKind {
    #[default]
    Terms,
    Text,
    Paragraph,
    Choice,
    Unknown(String),
}

impl FormFieldKind {
    pub fn name(&self) -> &str {
        match self {
            Self::Terms => "TERMS",
            Self::Text => "TEXT_INPUT",
            Self::Paragraph => "PARAGRAPH",
            Self::Choice => "MULTIPLE_CHOICE",
            Self::Unknown(name) => name,
        }
    }
}

impl Serialize for FormFieldKind {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for FormFieldKind {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let name = String::deserialize(d)?;
        Ok(match name.as_str() {
            "TERMS" => Self::Terms,
            "TEXT_INPUT" => Self::Text,
            "PARAGRAPH" => Self::Paragraph,
            "MULTIPLE_CHOICE" => Self::Choice,
            _ => Self::Unknown(name),
        })
    }
}

/// What the form of a guild accepts, in characters or in entries (U).
pub mod form_limits {
    pub const FIELDS: usize = 5;
    pub const RULES: usize = 16;
    pub const RULE: usize = 300;
    pub const LABEL: usize = 300;
    pub const CHOICES: usize = 8;
    pub const CHOICE: usize = 150;
    pub const TEXT: usize = 150;
    pub const PARAGRAPH: usize = 1000;
    pub const DESCRIPTION: usize = 300;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum JoinStatus {
    Started,
    /// Moderators have to decide.
    Submitted,
    Rejected,
    Approved,
    #[default]
    #[serde(other)]
    Unknown,
}

/// What became of our answers (U).
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct JoinRequest {
    pub guild_id: Snowflake,
    pub user_id: Snowflake,
    #[serde(deserialize_with = "null_default")]
    pub application_status: JoinStatus,
    pub rejection_reason: Option<String>,
}

// ---- Integrations --------------------------------------------------------------------

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Integration {
    /// A number, but for one of Twitch (U).
    pub id: String,
    pub name: String,
    /// `twitch`, `youtube`, `discord` for an application, or `guild_subscription`.
    #[serde(rename = "type")]
    pub kind: String,
    pub enabled: bool,
    #[serde(deserialize_with = "null_default")]
    pub account: IntegrationAccount,
    /// What subscribers receive.
    pub role_id: Option<Snowflake>,
    pub subscriber_count: Option<u64>,
    pub synced_at: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub revoked: bool,
    pub application: Option<IntegrationApplication>,
    #[serde(deserialize_with = "null_default")]
    pub scopes: Vec<String>,
    /// Who added it. Unknown for the oldest ones.
    pub user: Option<User>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct IntegrationAccount {
    pub id: String,
    pub name: String,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct IntegrationApplication {
    pub id: Snowflake,
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub description: String,
    pub icon: Option<String>,
    pub bot: Option<User>,
}

int_enum! { CommandTarget { Role = 1, User = 2, Channel = 3 } default Role }

/// Who may use a command, or those of a whole application when `id` is its own.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CommandPermissions {
    pub id: Snowflake,
    pub application_id: Snowflake,
    #[serde(deserialize_with = "null_default")]
    pub permissions: Vec<CommandPermission>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CommandPermission {
    /// The guild itself for everyone, its number minus one for every channel.
    pub id: Snowflake,
    #[serde(rename = "type")]
    pub kind: CommandTarget,
    pub permission: bool,
}

// ---- Templates --------------------------------------------------------------------------

/// A copy of a guild, without its people nor its messages, from which others are made.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GuildTemplate {
    pub code: String,
    pub name: String,
    pub description: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub usage_count: u64,
    pub creator: Option<User>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub source_guild_id: Option<Snowflake>,
    #[serde(deserialize_with = "null_default")]
    pub serialized_source_guild: TemplateGuild,
    /// The guild has changed since.
    #[serde(deserialize_with = "null_default")]
    pub is_dirty: bool,
}

/// Its numbers are not real identifiers.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TemplateGuild {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub roles: Vec<TemplateRole>,
    #[serde(deserialize_with = "null_default")]
    pub channels: Vec<TemplateChannel>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TemplateRole {
    pub id: Snowflake,
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub color: u32,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TemplateChannel {
    pub id: Snowflake,
    #[serde(rename = "type")]
    pub kind: crate::ChannelKind,
    pub name: String,
    pub parent_id: Option<Snowflake>,
    #[serde(deserialize_with = "null_default")]
    pub position: i32,
}

/// The address that a guild chose for its invitation.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct VanityUrl {
    pub code: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub uses: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rules_keep_what_they_do_not_know() {
        // The example of the documentation, with a field and an action of the future.
        let wire = json!({
            "id": "969707018069872670", "guild_id": "613425648685547541", "name": "Keyword Filter 1",
            "creator_id": "423457898095789043", "trigger_type": 1, "event_type": 1,
            "actions": [
                { "type": 1, "metadata": { "custom_message": "Please stop" } },
                { "type": 2, "metadata": { "channel_id": "123456789123456789" } },
                { "type": 3, "metadata": { "duration_seconds": 60 } },
                { "type": 9, "metadata": { "volume": 11 } },
            ],
            "trigger_metadata": { "keyword_filter": ["cat*"], "regex_patterns": ["(b|c)at"], "mood": "good" },
            "enabled": true, "exempt_roles": ["323456789123456789"], "exempt_channels": [],
        });
        let rule: AutoModRule = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(rule.trigger_type, RuleTrigger::Keyword);
        assert_eq!(rule.actions[2].metadata.duration_seconds, Some(60));
        assert_eq!(serde_json::to_value(rule).unwrap(), wire);
        let bare: AutoModRule =
            serde_json::from_value(json!({ "id": "1", "trigger_type": 3, "actions": [{ "type": 1 }] })).unwrap();
        assert_eq!(bare.actions[0].metadata, ActionMetadata::default());
    }

    #[test]
    fn each_trigger_has_its_actions() {
        use RuleActionKind::*;
        let allowed = |t: RuleTrigger| [Block, Alert, Timeout, Quarantine].map(|a| t.allows(a));
        assert_eq!(allowed(RuleTrigger::Keyword), [true, true, true, false]);
        assert_eq!(allowed(RuleTrigger::Spam), [true, true, false, false]);
        assert_eq!(allowed(RuleTrigger::Preset), [true, true, false, false]);
        assert_eq!(allowed(RuleTrigger::Mentions), [true, true, true, false]);
        assert_eq!(allowed(RuleTrigger::Profile), [false, true, false, true]);
    }

    #[test]
    fn forms_are_sent_back_whole() {
        let wire = json!({ "field_type": "MULTIPLE_CHOICE", "label": "Which?", "description": null, "required": true,
            "choices": ["a", "b"], "automations": null });
        let mut field: FormField = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(field.field_type, FormFieldKind::Choice);
        field.response = Some(1.into());
        let mut expected = wire;
        expected["response"] = 1.into();
        assert_eq!(serde_json::to_value(field).unwrap(), expected);
        let odd: FormField = serde_json::from_value(json!({ "field_type": "VERIFICATION" })).unwrap();
        assert_eq!(serde_json::to_value(odd).unwrap()["field_type"], "VERIFICATION");
    }

    #[test]
    fn answers_of_the_server_are_read() {
        let onboarding: Onboarding = serde_json::from_value(json!({
            "guild_id": "1", "enabled": true, "mode": 0, "default_channel_ids": ["5"], "responses": ["7"],
            "onboarding_prompts_seen": { "6": 1_700_000_000_000u64 }, "onboarding_responses_seen": null,
            "prompts": [{ "id": "6", "type": 0, "title": "What?", "single_select": false, "required": true, "in_onboarding": true,
                "options": [{ "id": "7", "title": "Chat", "description": "", "role_ids": [], "channel_ids": ["5"],
                    "emoji": { "id": null, "name": "😀", "animated": false } }] }],
        }))
        .unwrap();
        assert_eq!(onboarding.onboarding_prompts_seen[&Snowflake(6)], 1_700_000_000_000);
        assert_eq!(onboarding.prompts[0].options[0].emoji.as_ref().unwrap().name.as_deref(), Some("😀"));

        // Numbers as numbers, and a lot of `null`.
        let template: GuildTemplate = serde_json::from_value(json!({
            "code": "2TffvPucqHkN", "name": "Blank", "description": null, "usage_count": 3, "is_dirty": null,
            "serialized_source_guild": { "name": "Blank", "roles": [{ "id": 0, "name": "@everyone", "color": 0 }],
                "channels": [{ "id": 2, "type": 0, "name": "general", "parent_id": 1, "position": 0 }] },
        }))
        .unwrap();
        assert_eq!(template.serialized_source_guild.channels[0].parent_id, Some(Snowflake(1)));

        let request: JoinRequest =
            serde_json::from_value(json!({ "guild_id": "1", "application_status": "APPROVED" })).unwrap();
        assert_eq!(request.application_status, JoinStatus::Approved);
        let partners: Integration =
            serde_json::from_value(json!({ "id": "twitch-partners", "name": "x", "type": "twitch", "account": null }))
                .unwrap();
        assert_eq!(partners.id, "twitch-partners");
    }
}
