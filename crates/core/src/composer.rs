//! Helpers of the message field. Pure functions: the text belongs to the interface.

use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum QueryKind {
    /// `@`
    Mention,
    /// `#`
    Channel,
    /// `:`, after two letters.
    Emoji,
    /// `/`, at the very start.
    Command,
}

/// The word under the cursor, when suggestions could finish it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Query {
    pub kind: QueryKind,
    /// Without its first character.
    pub text: String,
    /// What the suggestion replaces, in bytes.
    pub range: Range<usize>,
}

/// Looks for something to complete before `cursor`, a byte offset.
pub fn query_at(text: &str, cursor: usize) -> Option<Query> {
    let before = text.get(..cursor)?;
    if in_code(before) {
        return None;
    }
    if let Some(command) = before.strip_prefix('/')
        && !command.contains(char::is_whitespace)
    {
        return Some(Query { kind: QueryKind::Command, text: command.to_owned(), range: 0..cursor });
    }
    let (start, symbol) = before.char_indices().rev().find(|(_, c)| c.is_whitespace() || "@#:".contains(*c))?;
    let word = &before[start + symbol.len_utf8()..];
    let opens = |c: char| c.is_whitespace() || "([{\"'*_~|>".contains(c);
    let starts_word = before[..start].chars().next_back().is_none_or(opens);
    let kind = match symbol {
        '@' => QueryKind::Mention,
        '#' => QueryKind::Channel,
        // Not for `:)`, nor for hours.
        ':' if word.chars().count() >= 2 && word.chars().all(|c| c.is_alphanumeric() || c == '_') => QueryKind::Emoji,
        _ => return None,
    };
    starts_word.then(|| Query { kind, text: word.to_owned(), range: start..cursor })
}

fn in_code(before: &str) -> bool {
    let blocks = before.matches("```").count();
    let line = before.rsplit('\n').next().unwrap_or(before);
    blocks % 2 == 1 || line.replace("```", "").matches('`').count() % 2 == 1
}

/// Text commands the client itself understands, as the official one does.
pub fn expand_command(content: &str) -> Option<String> {
    let (name, rest) = content.strip_prefix('/')?.split_once(' ').unwrap_or((&content[1..], ""));
    let rest = rest.trim();
    let after = |ending: &str| if rest.is_empty() { ending.to_owned() } else { format!("{rest} {ending}") };
    Some(match name {
        // Escaped, or the underscores would make the face italic.
        "shrug" => after(r"¯\\\_(ツ)\_/¯"),
        "tableflip" => after("(╯°□°)╯︵ ┻━┻"),
        "unflip" => after("┬─┬ノ( º _ ºノ)"),
        "me" if !rest.is_empty() => format!("_{rest}_"),
        "spoiler" if !rest.is_empty() => format!("||{rest}||"),
        _ => return None,
    })
}

/// Longest first, since `:)` starts several of them.
const EMOTICONS: [(&str, &str); 24] = [
    (">:(", "😠"),
    (":'(", "😢"),
    (":-)", "🙂"),
    (":-(", "🙁"),
    (":-D", "😄"),
    (":-P", "😛"),
    (":-O", "😮"),
    (":-|", "😐"),
    (";-)", "😉"),
    ("8-)", "😎"),
    ("</3", "💔"),
    (":)", "🙂"),
    ("=)", "🙂"),
    (":(", "🙁"),
    ("=(", "🙁"),
    (":D", "😄"),
    ("=D", "😄"),
    (":P", "😛"),
    (":p", "😛"),
    (":O", "😮"),
    (":o", "😮"),
    (":|", "😐"),
    (";)", "😉"),
    ("<3", "❤️"),
];

/// Turns the emoticons standing alone between spaces into emoji, except in code.
pub fn emoticons(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut start = 0;
    for word in text.split_inclusive(char::is_whitespace) {
        let bare = word.trim_end();
        let emoji = EMOTICONS.iter().find(|(e, _)| *e == bare).filter(|_| !in_code(&text[..start]));
        match emoji {
            Some((_, emoji)) => {
                out.push_str(emoji);
                out.push_str(&word[bare.len()..]);
            }
            None => out.push_str(word),
        }
        start += word.len();
    }
    out
}

/// A message starting by `@silent` notifies nobody. Returns the rest of it.
pub fn silent(content: &str) -> Option<&str> {
    let rest = content.strip_prefix("@silent")?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim_start())
}

/// Replaces the names chosen among suggestions by what the server expects.
/// `chosen` pairs each label with its wire form.
pub fn to_wire(text: &str, chosen: &[(String, String)]) -> String {
    // Longer labels first: `@Ann` must not take the start of `@Anna`.
    let mut chosen: Vec<_> = chosen.iter().filter(|(label, _)| !label.is_empty()).collect();
    chosen.sort_by_key(|(label, _)| std::cmp::Reverse(label.len()));
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        match chosen.iter().find(|(label, _)| rest.starts_with(label.as_str())) {
            Some((label, wire)) => {
                out.push_str(wire);
                rest = &rest[label.len()..];
            }
            None => {
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    out
}

/// Cuts a text too long for one message, between lines or words when possible.
pub fn split_message(text: &str, limit: usize) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some((end, _)) = rest.char_indices().nth(limit).filter(|_| limit > 0) {
        let head = &rest[..end];
        let cut = head.rfind('\n').or_else(|| head.rfind(' ')).filter(|i| *i > end / 2).unwrap_or(end);
        parts.push(rest[..cut].trim_end());
        rest = rest[cut..].trim_start_matches(['\n', ' ']);
    }
    if !rest.is_empty() || parts.is_empty() {
        parts.push(rest);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_end(text: &str) -> Option<(QueryKind, String, Range<usize>)> {
        query_at(text, text.len()).map(|q| (q.kind, q.text, q.range))
    }

    #[test]
    fn finds_what_to_complete() {
        assert_eq!(at_end("hé @lo"), Some((QueryKind::Mention, "lo".into(), 4..7)));
        assert_eq!(at_end("@"), Some((QueryKind::Mention, "".into(), 0..1)));
        assert_eq!(at_end("see (#gen"), Some((QueryKind::Channel, "gen".into(), 5..9)));
        assert_eq!(at_end(":smi"), Some((QueryKind::Emoji, "smi".into(), 0..4)));
        assert_eq!(at_end("/ba"), Some((QueryKind::Command, "ba".into(), 0..3)));
        for none in ["", "hello", "me@home", "12:30", ":)", ":s", "`@lo", "```\n@lo", "/ban me", "@lo x"] {
            assert_eq!(at_end(none), None, "{none:?}");
        }
        assert_eq!(query_at("@é", 2), None, "inside a character");
    }

    #[test]
    fn chosen_names_are_sent_as_mentions() {
        let chosen = [("@Ann".to_owned(), "<@1>".to_owned()), ("@Anna".to_owned(), "<@2>".to_owned())];
        assert_eq!(to_wire("@Anna and @Ann, é", &chosen), "<@2> and <@1>, é");
    }

    #[test]
    fn text_commands() {
        assert_eq!(expand_command("/shrug").unwrap(), r"¯\\\_(ツ)\_/¯");
        assert_eq!(expand_command("/spoiler no way").unwrap(), "||no way||");
        assert_eq!(expand_command("/me"), None);
        assert_eq!(expand_command("hello"), None);
    }

    #[test]
    fn emoticons_become_emoji_outside_of_code() {
        assert_eq!(emoticons("hi :) you ;)\n<3"), "hi 🙂 you 😉\n❤️");
        assert_eq!(emoticons("`a :) b` 12:0 (:)"), "`a :) b` 12:0 (:)");
        assert_eq!(emoticons(""), "");
    }

    #[test]
    fn silent_messages() {
        assert_eq!(silent("@silent hello"), Some("hello"));
        assert_eq!(silent("@silent"), Some(""));
        assert_eq!(silent("@silently"), None);
        assert_eq!(silent("hey @silent"), None);
    }

    #[test]
    fn long_messages_are_cut_between_words() {
        assert_eq!(split_message("hello", 10), ["hello"]);
        assert_eq!(split_message("aaaa bbbb cccc", 10), ["aaaa bbbb", "cccc"]);
        assert_eq!(split_message(&"é".repeat(25), 10).len(), 3);
        assert_eq!(split_message("", 10), [""]);
    }
}
