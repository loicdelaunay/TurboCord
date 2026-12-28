//! Slash commands: finding them, and reading what was written in their options.

use crate::i18n::{Lang, Text, bots as t};
use gpui_kit::SharedString;
use serde_json::{Value, json};
use std::sync::Arc;
use turbocord_core::{
    Snowflake,
    client::{AppCommand, AppCommandIndex, CommandOption, OptionValue},
};

/// Kinds of [`CommandOption`].
pub mod kind {
    pub const SUB_COMMAND: u8 = 1;
    pub const GROUP: u8 = 2;
    pub const TEXT: u8 = 3;
    pub const INTEGER: u8 = 4;
    pub const BOOLEAN: u8 = 5;
    pub const USER: u8 = 6;
    pub const CHANNEL: u8 = 7;
    pub const ROLE: u8 = 8;
    pub const MENTIONABLE: u8 = 9;
    pub const NUMBER: u8 = 10;
    pub const FILE: u8 = 11;
}

/// What the application does by itself, without any other program.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct BuiltIn {
    pub name: &'static str,
    pub description: Text,
    pub guild_only: bool,
}

pub const BUILT_IN: [BuiltIn; 7] = [
    BuiltIn { name: "shrug", description: t::SHRUG, guild_only: false },
    BuiltIn { name: "tableflip", description: t::TABLEFLIP, guild_only: false },
    BuiltIn { name: "unflip", description: t::UNFLIP, guild_only: false },
    BuiltIn { name: "me", description: t::ME, guild_only: false },
    BuiltIn { name: "spoiler", description: t::SPOILER, guild_only: false },
    BuiltIn { name: "silent", description: t::SILENT, guild_only: false },
    BuiltIn { name: "nick", description: t::NICK, guild_only: true },
];

/// A command as it is typed, sub-command included.
#[derive(Clone, Debug)]
pub struct Slash {
    index: Arc<AppCommandIndex>,
    at: usize,
    /// Kind and name of the groups and sub-commands, outermost first.
    path: Vec<(u8, String)>,
    /// Such as `config set colour`.
    pub name: String,
    pub description: String,
    pub options: Vec<CommandOption>,
}

pub fn localized<'a>(name: &'a str, other: &'a Option<String>) -> &'a str {
    other.as_deref().filter(|n| !n.is_empty()).unwrap_or(name)
}

impl Slash {
    pub fn command(&self) -> &AppCommand {
        &self.index.application_commands[self.at]
    }

    pub fn application(&self) -> SharedString {
        application(&self.index, self.command().application_id)
    }

    /// Puts the options back in the sub-command they are of.
    pub fn wrap(&self, options: Vec<OptionValue>) -> Vec<OptionValue> {
        self.path.iter().rev().fold(options, |options, (kind, name)| {
            vec![OptionValue { kind: *kind, name: name.clone(), value: None, options, focused: false }]
        })
    }
}

pub fn application(index: &AppCommandIndex, id: Snowflake) -> SharedString {
    index.applications.iter().find(|a| a.id == id).map(|a| a.name.clone()).unwrap_or_default().into()
}

/// Every command that can be typed, sub-commands apart, sorted by application.
pub fn all(index: &Arc<AppCommandIndex>) -> Vec<Slash> {
    fn add(root: &Slash, options: &[CommandOption], out: &mut Vec<Slash>) {
        let nested = |o: &&CommandOption| matches!(o.kind, kind::SUB_COMMAND | kind::GROUP);
        if !options.iter().any(|o| nested(&o)) {
            out.push(Slash { options: options.to_vec(), ..root.clone() });
        }
        for option in options.iter().filter(nested) {
            let mut sub = root.clone();
            sub.path.push((option.kind, option.name.clone()));
            sub.name = format!("{} {}", root.name, localized(&option.name, &option.name_localized));
            sub.description = localized(&option.description, &option.description_localized).to_owned();
            // Groups are one level deep: whatever a server says, this ends.
            if sub.path.len() <= 2 {
                add(&sub, &option.options, out);
            }
        }
    }
    let mut found = Vec::new();
    for (at, command) in index.application_commands.iter().enumerate().filter(|(_, c)| c.kind == 1) {
        let root = Slash {
            index: index.clone(),
            at,
            path: Vec::new(),
            name: localized(&command.name, &command.name_localized).to_owned(),
            description: localized(&command.description, &command.description_localized).to_owned(),
            options: Vec::new(),
        };
        add(&root, &command.options, &mut found);
    }
    found.sort_by_cached_key(|s| (s.application().to_lowercase(), s.command().application_id, s.name.clone()));
    found
}

/// Whether `typed`, without its slash, can be the beginning of `name`.
pub fn matches(name: &str, typed: &str) -> bool {
    let (name, typed) = (name.to_lowercase(), typed.to_lowercase());
    name.starts_with(&typed) || !typed.contains(' ') && !typed.is_empty() && name.contains(&typed)
}

/// Reads what was typed in an option that takes free text or a number.
pub fn read(option: &CommandOption, text: &str, lang: Lang) -> Result<Value, String> {
    if !option.choices.is_empty() {
        // Written in full rather than picked.
        let same = |c: &&turbocord_model::gateway::Choice| {
            localized(&c.name, &c.name_localized).to_lowercase() == text.trim().to_lowercase()
        };
        return option.choices.iter().find(same).map(|c| c.value.clone()).ok_or_else(|| t::CHOOSE.get(lang).into());
    }
    let within = |number: f64| {
        let low = option.min_value.filter(|min| number < *min);
        let high = option.max_value.filter(|max| number > *max);
        match (low, high) {
            (Some(min), _) => Err(t::at_least(lang, min)),
            (_, Some(max)) => Err(t::at_most(lang, max)),
            _ => Ok(()),
        }
    };
    match option.kind {
        kind::TEXT => {
            let length = text.chars().count() as u32;
            if option.min_length.is_some_and(|min| length < min) {
                return Err(t::too_short(lang, option.min_length.unwrap_or(0)));
            }
            if option.max_length.is_some_and(|max| length > max) {
                return Err(t::too_long(lang, option.max_length.unwrap_or(0)));
            }
            Ok(json!(text))
        }
        kind::INTEGER => {
            let number: i64 = text.trim().parse().map_err(|_| t::WHOLE_NUMBER.get(lang).to_owned())?;
            within(number as f64).map(|()| json!(number))
        }
        kind::NUMBER => {
            let number = text.trim().replace(',', ".").parse::<f64>().ok().filter(|n| n.is_finite());
            let number = number.ok_or_else(|| t::NUMBER.get(lang).to_owned())?;
            within(number).map(|()| json!(number))
        }
        _ => Err(t::CHOOSE.get(lang).into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index() -> Arc<AppCommandIndex> {
        Arc::new(
            serde_json::from_value(json!({
                "applications": [{ "id": "1", "name": "Zebra" }, { "id": "2", "name": "Ant" }],
                "application_commands": [
                    { "id": "10", "application_id": "1", "type": 1, "name": "ban", "options": [{ "type": 6, "name": "who" }] },
                    { "id": "11", "application_id": "2", "type": 1, "name": "config", "options": [
                        { "type": 1, "name": "show" },
                        { "type": 2, "name": "set", "options": [{ "type": 1, "name": "colour", "options": [{ "type": 3, "name": "value" }] }] } ] },
                    { "id": "12", "application_id": "1", "type": 3, "name": "Translate" },
                ],
            }))
            .unwrap(),
        )
    }

    #[test]
    fn sub_commands_are_commands_of_their_own() {
        let all = all(&index());
        let names: Vec<_> = all.iter().map(|s| (s.application().to_string(), s.name.as_str())).collect();
        let expected = [("Ant", "config set colour"), ("Ant", "config show"), ("Zebra", "ban")];
        assert_eq!(names, expected.map(|(a, n)| (a.to_owned(), n)));
        assert_eq!(all[0].options[0].name, "value");
        let value =
            OptionValue { kind: 3, name: "value".into(), value: Some(json!("red")), options: vec![], focused: false };
        let wrapped = serde_json::to_value(all[0].wrap(vec![value])).unwrap();
        assert_eq!(
            wrapped,
            json!([{ "type": 2, "name": "set", "options": [
                { "type": 1, "name": "colour", "options": [{ "type": 3, "name": "value", "value": "red" }] } ] }])
        );
        assert!(matches("config set colour", "config s") && matches("ban", "BA") && matches("weather", "eat"));
        assert!(!matches("ban", "ban x") && !matches("config show", "x"));
    }

    #[test]
    fn values_are_checked_before_leaving() {
        let option = |value: Value| serde_json::from_value::<CommandOption>(value).unwrap();
        let en = |o: &CommandOption, text: &str| read(o, text, Lang::English);
        let count = option(json!({ "type": 4, "name": "n", "min_value": 1, "max_value": 10 }));
        assert_eq!(en(&count, " 7 "), Ok(json!(7)));
        assert!(en(&count, "11").is_err() && en(&count, "0").is_err() && en(&count, "2.5").is_err());
        assert_eq!(en(&option(json!({ "type": 10, "name": "n" })), "2,5"), Ok(json!(2.5)));
        let text = option(json!({ "type": 3, "name": "t", "min_length": 2, "max_length": 3 }));
        assert!(en(&text, "é").is_err() && en(&text, "abcd").is_err());
        assert_eq!(en(&text, "été"), Ok(json!("été")));
        let choice = option(json!({ "type": 3, "name": "c", "choices": [{ "name": "Small", "value": "s" }] }));
        assert_eq!(en(&choice, "small"), Ok(json!("s")));
        assert!(en(&choice, "huge").is_err());
    }
}
