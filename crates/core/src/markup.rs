//! What Discord's markup means, for places that cannot display it.

use crate::{Key, state::State};
use turbocord_model::Snowflake;

/// A token of the form `<...>`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tag<'a> {
    User(Snowflake),
    Role(Snowflake),
    Channel(Snowflake),
    Emoji(&'a str),
    Command(&'a str),
}

fn tag(inner: &str) -> Option<Tag<'_>> {
    let id = |s: &str| s.parse().ok();
    if let Some(rest) = inner.strip_prefix("@&") {
        id(rest).map(Tag::Role)
    } else if let Some(rest) = inner.strip_prefix('@') {
        id(rest.trim_start_matches('!')).map(Tag::User)
    } else if let Some(rest) = inner.strip_prefix('#') {
        id(rest).map(Tag::Channel)
    } else if let Some(rest) = inner.strip_prefix('/') {
        rest.split_once(':').map(|(name, _)| Tag::Command(name))
    } else {
        let rest = inner.strip_prefix("a:").or_else(|| inner.strip_prefix(':'))?;
        rest.split_once(':').filter(|(_, n)| n.parse::<Snowflake>().is_ok()).map(|(name, _)| Tag::Emoji(name))
    }
}

/// One paragraph of readable text: mentions by name, spoilers hidden, no styles.
pub fn plain(state: &State, channel: Key, content: &str) -> String {
    let mut out = String::with_capacity(content.len());
    let mut rest = content;
    let mut spoiler = false;
    while let Some(c) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("||") {
            // Without its end it is ordinary text.
            if spoiler || after.contains("||") {
                spoiler = !spoiler;
                rest = after;
                if spoiler {
                    out.push('█');
                    out.push('█');
                    out.push('█');
                }
                continue;
            }
        }
        if spoiler {
            rest = &rest[c.len_utf8()..];
            continue;
        }
        if c == '<'
            && let Some(end) = rest.find('>')
            && let Some(tag) = tag(&rest[1..end])
        {
            out.push_str(&describe(state, channel, tag));
            rest = &rest[end + 1..];
            continue;
        }
        if let Some(escaped) = rest.strip_prefix('\\').and_then(|r| r.chars().next())
            && escaped.is_ascii_punctuation()
        {
            out.push(escaped);
            rest = &rest[1 + escaped.len_utf8()..];
            continue;
        }
        if let Some(mark) = ["***", "**", "__", "~~", "```", "`"].into_iter().find(|m| rest.starts_with(m)) {
            rest = &rest[mark.len()..];
            continue;
        }
        out.push(if c == '\n' { ' ' } else { c });
        rest = &rest[c.len_utf8()..];
    }
    out.trim().to_owned()
}

/// Rewrites the tags of a text for which `f` gives something else.
fn rewrite(content: &str, mut f: impl FnMut(Tag, &str) -> Option<String>) -> String {
    let mut out = String::with_capacity(content.len());
    let mut rest = content;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest.find('>');
        match end.and_then(|end| Some((f(tag(&rest[1..end])?, &rest[..=end])?, end))) {
            Some((name, end)) => {
                out.push_str(&name);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('<');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The same text for another server, where identifiers mean nothing: styles
/// stay, mentions and custom emoji become their names.
pub fn portable(state: &State, channel: Key, content: &str) -> String {
    rewrite(content, |tag, _| Some(describe(state, channel, tag)))
}

/// The text to edit, with names instead of identifiers, and what each of them
/// stands for: see [`crate::composer::to_wire`].
pub fn editable(state: &State, channel: Key, content: &str) -> (String, Vec<(String, String)>) {
    let mut names: Vec<(String, String)> = Vec::new();
    let text = rewrite(content, |tag, raw| {
        let name = describe(state, channel, tag);
        let known = names.iter().find(|(label, _)| *label == name);
        // An unknown name, or that of someone else too, stays as it is.
        if name.contains('…') || matches!(tag, Tag::Command(_)) || known.is_some_and(|(_, wire)| wire != raw) {
            return None;
        }
        if known.is_none() {
            names.push((name.clone(), raw.to_owned()));
        }
        Some(name)
    });
    // The same words may also be there as plain text.
    if crate::composer::to_wire(&text, &names) == content { (text, names) } else { (content.to_owned(), Vec::new()) }
}

fn describe(state: &State, channel: Key, tag: Tag) -> String {
    match tag {
        Tag::User(id) => match state.user(channel.with(id)) {
            Some(user) => format!("@{}", state.display_name(channel, user)),
            None => "@…".into(),
        },
        Tag::Role(id) => {
            let guild = state.guild_of(channel).and_then(|g| state.guild(g));
            format!("@{}", guild.and_then(|g| g.role(id)).map_or("…", |r| &r.name))
        }
        Tag::Channel(id) => match state.channel(channel.with(id)) {
            Some(_) => format!("#{}", state.channel_name(channel.with(id))),
            None => "#…".into(),
        },
        Tag::Emoji(name) => format!(":{name}:"),
        Tag::Command(name) => format!("/{name}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::InstanceId;

    #[test]
    fn styles_and_secrets_are_dropped() {
        let state = State::default();
        let plain = |text| plain(&state, Key::new(InstanceId(1), Snowflake(1)), text);
        assert_eq!(plain("**bold** `code` ~~x~~\nsecond"), "bold code x second");
        assert_eq!(plain("the end is ||he dies||!"), "the end is ███!");
        assert_eq!(plain("a || b"), "a || b");
        assert_eq!(plain("<:wave:123> <a:run:4> <@99> <3 \\*"), ":wave: :run: @… <3 *");
        assert_eq!(plain("é<é>"), "é<é>");
    }

    #[test]
    fn identifiers_do_not_leave_their_server() {
        let state = State::default();
        let here = Key::new(InstanceId(1), Snowflake(1));
        let there = portable(&state, here, "**hi** <@99> <@&3> <#4> <:wave:123>\n<a:run:4> <t:5> <3 `<@!99>` <");
        assert_eq!(there, "**hi** @… @… #… :wave:\n:run: <t:5> <3 `@…` <");
    }

    #[test]
    fn names_to_edit_go_back_to_what_they_stood_for() {
        let state = State::default();
        let here = Key::new(InstanceId(1), Snowflake(1));
        let content = "<:wave:123> <:wave:123> <a:run:7> <@99> ok";
        let (text, names) = editable(&state, here, content);
        assert_eq!(text, ":wave: :wave: :run: <@99> ok");
        assert_eq!(crate::composer::to_wire(&text, &names), content);
        // Names that would not come back as they were: better leave it all.
        for content in [":wave: <:wave:123>", "<:wave:123> <:wave:7>"] {
            assert_eq!(editable(&state, here, content), (content.to_owned(), Vec::new()));
        }
    }
}
