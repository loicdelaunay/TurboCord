//! What administers a guild, and what its newcomers answer.

use super::{Core, actions::forward};
use crate::{InstanceId, Key, Result};
use turbocord_client::*;
use turbocord_model::*;

forward! {
    automod_rules(guild) -> Vec<AutoModRule> = |rest, id| rest.automod_rules(id);
    create_automod_rule(guild, rule: AutoModRuleEdit) -> AutoModRule = |rest, id| rest.create_automod_rule(id, &rule);
    edit_automod_rule(guild, rule: Snowflake, edit: AutoModRuleEdit) -> AutoModRule =
        |rest, id| rest.edit_automod_rule(id, rule, &edit);
    delete_automod_rule(guild, rule: Snowflake) -> () = |rest, id| rest.delete_automod_rule(id, rule);

    /// The questions of a guild, with our answers.
    onboarding(guild) -> Onboarding = |rest, id| rest.onboarding(id);
    edit_onboarding(guild, edit: OnboardingEdit) -> Onboarding = |rest, id| rest.edit_onboarding(id, &edit);
    /// The rules to accept before writing.
    member_verification(guild) -> MemberVerification = |rest, id| rest.member_verification(id);
    edit_member_verification(guild, edit: VerificationEdit) -> MemberVerification =
        |rest, id| rest.edit_member_verification(id, &edit);

    integrations(guild) -> Vec<Integration> = |rest, id| rest.integrations(id);
    /// Also takes its bot and its webhooks away.
    delete_integration(guild, integration: String) -> () = |rest, id| rest.delete_integration(id, &integration);
    command_permissions(guild, application: Snowflake) -> Vec<CommandPermissions> =
        |rest, id| rest.command_permissions(id, application);
    /// Replaces them all. `command` is the application itself for all of its commands.
    edit_command_permissions(
        guild, application: Snowflake, command: Snowflake, permissions: Vec<CommandPermission>
    ) -> CommandPermissions = |rest, id| rest.edit_command_permissions(id, application, command, &permissions);

    guild_templates(guild) -> Vec<GuildTemplate> = |rest, id| rest.guild_templates(id);
    create_template(guild, template: TemplateEdit) -> GuildTemplate = |rest, id| rest.create_template(id, &template);
    edit_template(guild, code: String, edit: TemplateEdit) -> GuildTemplate =
        |rest, id| rest.edit_template(id, &code, &edit);
    sync_template(guild, code: String) -> GuildTemplate = |rest, id| rest.sync_template(id, &code);
    delete_template(guild, code: String) -> () = |rest, id| rest.delete_template(id, &code);

    vanity_url(guild) -> VanityUrl = |rest, id| rest.vanity_url(id);
    /// `None` gives it up.
    set_vanity_url(guild, code: Option<String>) -> VanityUrl = |rest, id| rest.set_vanity_url(id, code.as_deref());
    guild_figures(guild) -> GuildFigures = |rest, id| rest.guild_figures(id);
}

impl Core {
    /// Sends the filled form of [`Self::member_verification`]. The answer says whether that is
    /// enough, or whether moderators have to agree.
    pub async fn accept_rules(&self, guild: Key, form: MemberVerification) -> Result<JoinRequest> {
        let request =
            self.request(guild.instance, move |rest| async move { rest.accept_rules(guild.id, &form).await }).await?;
        let known = request.clone();
        self.0.update(|state, fx| state.join_request(guild.instance, guild.id, Some(known), fx));
        Ok(request)
    }

    /// Answers the questions of a guild, on arrival or later.
    pub async fn answer_onboarding(&self, guild: Key, answers: OnboardingAnswers) -> Result<()> {
        let first = self.read(|s| {
            let me = s.instance(guild.instance).map(|i| i.me.id);
            !me.zip(s.guild(guild)).is_some_and(|(me, state)| state.is_onboarded(me))
        });
        let work = move |rest: Rest| async move { rest.answer_onboarding(guild.id, &answers, first).await };
        self.request(guild.instance, work).await?;
        self.0.update(|state, fx| state.onboarded(guild, fx));
        Ok(())
    }

    /// Looks at a template without using it.
    pub async fn template(&self, instance: InstanceId, code: String) -> Result<GuildTemplate> {
        self.request(instance, move |rest| async move { rest.template(&code).await }).await
    }

    /// Creates a guild from a template.
    pub async fn use_template(
        &self,
        instance: InstanceId,
        code: String,
        name: String,
        icon: Option<ImageData>,
    ) -> Result<Guild> {
        self.request(instance, move |rest| async move { rest.use_template(&code, &name, icon).await }).await
    }
}
