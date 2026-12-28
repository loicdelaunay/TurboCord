//! Applications: slash commands, message components and forms.
//!
//! Answers come through the gateway.

use super::{Progress, Rest, Upload, answer, upload};
use crate::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use turbocord_model::{MessageFlags, Snowflake, gateway::Choice};

answer! {
    CommandOption {
        /// 1 sub-command, 2 group, 3 text, 4 integer, 5 boolean, 6 user,
        /// 7 channel, 8 role, 9 mentionable, 10 number, 11 file.
        #[serde(rename = "type")]
        kind: u8,
        name: String,
        name_localized: Option<String>,
        description: String,
        description_localized: Option<String>,
        required: bool,
        autocomplete: bool,
        choices: Vec<Choice>,
        options: Vec<CommandOption>,
        channel_types: Vec<u8>,
        min_value: Option<f64>,
        max_value: Option<f64>,
        min_length: Option<u32>,
        max_length: Option<u32>,
    }

    AppCommand {
        id: Snowflake,
        application_id: Snowflake,
        version: Snowflake,
        /// 1 typed with a slash, 2 on a user, 3 on a message.
        #[serde(rename = "type")]
        kind: u8,
        name: String,
        name_localized: Option<String>,
        description: String,
        description_localized: Option<String>,
        options: Vec<CommandOption>,
        nsfw: bool,
    }

    Application {
        id: Snowflake,
        name: String,
        description: String,
        icon: Option<String>,
        bot_id: Option<Snowflake>,
    }

    AppCommandIndex {
        applications: Vec<Application>,
        application_commands: Vec<AppCommand>,
    }
}

/// Where an interaction happens.
#[derive(Clone, Debug, Serialize)]
pub struct InteractionContext {
    pub application_id: Snowflake,
    pub channel_id: Snowflake,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guild_id: Option<Snowflake>,
    /// From [`crate::GatewayHandle::session_id`]: the answers go there.
    pub session_id: String,
    /// Repeated in the answers.
    pub nonce: String,
}

/// An option filled by the user. Sub-commands hold `options` and no `value`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OptionValue {
    #[serde(rename = "type")]
    pub kind: u8,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<OptionValue>,
    /// The option being typed, when asking for suggestions.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub focused: bool,
}

#[derive(Serialize)]
struct Interaction<'a> {
    #[serde(rename = "type")]
    kind: u8,
    #[serde(flatten)]
    context: &'a InteractionContext,
    #[serde(skip_serializing_if = "Option::is_none")]
    message_id: Option<Snowflake>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message_flags: Option<MessageFlags>,
    data: Value,
}

const COMMAND: u8 = 2;
const COMPONENT: u8 = 3;
const AUTOCOMPLETE: u8 = 4;
const MODAL: u8 = 5;

impl Rest {
    /// Commands usable in a guild.
    pub async fn guild_commands(&self, guild: Snowflake) -> Result<AppCommandIndex> {
        self.get(format!("/guilds/{guild}/application-command-index")).receive("commands").await
    }

    /// Commands usable in a private conversation.
    pub async fn channel_commands(&self, channel: Snowflake) -> Result<AppCommandIndex> {
        self.get(format!("/channels/{channel}/application-command-index")).receive("commands").await
    }

    /// Commands the account brings everywhere.
    pub async fn own_commands(&self) -> Result<AppCommandIndex> {
        self.get("/users/@me/application-command-index").receive("commands").await
    }

    /// `target` is the user or message a context command applies to.
    pub async fn run_command(
        &self,
        context: &InteractionContext,
        command: &AppCommand,
        options: &[OptionValue],
        target: Option<Snowflake>,
    ) -> Result<()> {
        self.interact(COMMAND, context, None, command_data(command, options, target)).await
    }

    /// The same with files, to which the options of kind 11 refer by position,
    /// their value being 0 for the first one.
    pub async fn run_command_with_files(
        &self,
        context: &InteractionContext,
        command: &AppCommand,
        options: &[OptionValue],
        files: &[Upload],
        progress: Option<Progress>,
    ) -> Result<()> {
        let mut data = command_data(command, options, None);
        if let Some(sent) = self.upload(context.channel_id, files, progress.clone()).await? {
            data["attachments"] = json!(sent.files());
            self.interact(COMMAND, context, None, data).await?;
            sent.used();
            return Ok(());
        }
        data["attachments"] = json!(upload::inline(files));
        let body = Interaction { kind: COMMAND, context, message_id: None, message_flags: None, data };
        self.post("/interactions").form(upload::with_files(&body, files, progress).await?).done().await
    }

    /// Asks for suggestions, received as [`turbocord_model::Event::AutocompleteResponse`].
    pub async fn autocomplete(
        &self,
        context: &InteractionContext,
        command: &AppCommand,
        options: &[OptionValue],
    ) -> Result<()> {
        self.interact(AUTOCOMPLETE, context, None, command_data(command, options, None)).await
    }

    /// Presses a button (`kind` 2, no values) or chooses in a menu.
    pub async fn use_component(
        &self,
        context: &InteractionContext,
        message: (Snowflake, MessageFlags),
        kind: u8,
        custom_id: &str,
        values: &[String],
    ) -> Result<()> {
        let mut data = json!({ "component_type": kind, "custom_id": custom_id });
        if kind != 2 {
            data["type"] = kind.into();
            data["values"] = values.into();
        }
        self.interact(COMPONENT, context, Some(message), data).await
    }

    /// Answers a form received as [`turbocord_model::Event::InteractionModalCreate`]. `components` mirrors
    /// the ones received, with the `value` or `values` of each field.
    pub async fn submit_modal(
        &self,
        context: &InteractionContext,
        modal: Snowflake,
        custom_id: &str,
        components: Value,
    ) -> Result<()> {
        let data = json!({ "id": modal, "custom_id": custom_id, "components": components });
        self.interact(MODAL, context, None, data).await
    }

    async fn interact(
        &self,
        kind: u8,
        context: &InteractionContext,
        message: Option<(Snowflake, MessageFlags)>,
        data: Value,
    ) -> Result<()> {
        let (message_id, message_flags) = message.unzip();
        let body = Interaction { kind, context, message_id, message_flags, data };
        self.post("/interactions").json(&body).done().await
    }
}

fn command_data(command: &AppCommand, options: &[OptionValue], target: Option<Snowflake>) -> Value {
    let mut data = json!({
        "id": command.id,
        "version": command.version,
        "name": command.name,
        "type": command.kind,
        "options": options,
        "attachments": [],
    });
    if let Some(target) = target {
        data["target_id"] = json!(target);
    }
    data
}
