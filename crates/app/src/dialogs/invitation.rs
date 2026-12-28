//! Where an invitation comes from. A code means nothing by itself: the server
//! that gave it is the only one to ask.

use turbocord_core::{InstanceId, State};

/// A code, with the server written before it if there was one.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Invitation {
    pub code: String,
    pub place: Place,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Place {
    /// Official Discord.
    Discord,
    /// A host, with its port when it is not the usual one.
    Host(String),
    /// Only a code was given.
    Unsaid,
}

fn is_code(text: &str) -> bool {
    (2..=64).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Reads `discord.gg/code`, `https://chat.example.org/invite/code`, or a code.
pub fn parse(text: &str) -> Option<Invitation> {
    let text = text.trim();
    let bare = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")).unwrap_or(text);
    let bare = bare.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/');
    let Some((host, path)) = bare.split_once('/') else {
        return is_code(bare).then(|| Invitation { code: bare.to_owned(), place: Place::Unsaid });
    };
    let host = host.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let code = path.strip_prefix("invite/");
    let (code, place) = match host {
        "discord.gg" => (code.unwrap_or(path), Place::Discord),
        "discord.com" | "discordapp.com" | "ptb.discord.com" | "canary.discord.com" => (code?, Place::Discord),
        host if !host.is_empty() => (code?, Place::Host(host.to_owned())),
        _ => return None,
    };
    is_code(code).then(|| Invitation { code: code.to_owned(), place })
}

/// The invitations found in a message, each once.
pub fn find(content: &str) -> Vec<Invitation> {
    const SHOWN: usize = 5;
    let mut found = Vec::new();
    // Most messages have none: only what looks like an address is read.
    for word in content.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '(' | ')' | '"' | '*' | '|')) {
        if !word.contains("discord.gg/") && !word.contains("/invite/") {
            continue;
        }
        let word = word.trim_end_matches(['.', ',', ';', ':', '!', '?', ']', '…']);
        if let Some(invitation) = parse(word).filter(|i| i.place != Place::Unsaid)
            && !found.contains(&invitation)
            && found.len() < SHOWN
        {
            found.push(invitation);
        }
    }
    found
}

/// The accounts we have on the server of an invitation, the current one first.
/// Every one of them when only a code was given.
pub fn accounts(state: &State, place: &Place, here: Option<InstanceId>) -> Vec<InstanceId> {
    let on = |i: &&turbocord_core::state::Instance| match place {
        Place::Discord => i.config.endpoints.quirks.official,
        Place::Host(host) => {
            let endpoints = &i.config.endpoints;
            [&endpoints.api, &endpoints.cdn, &endpoints.gateway].into_iter().any(|url| {
                let name = url.host_str().unwrap_or_default();
                match url.port() {
                    Some(port) => *host == format!("{name}:{port}"),
                    None => host == name,
                }
            })
        }
        Place::Unsaid => true,
    };
    let mut found: Vec<_> = state.instances.iter().filter(on).map(|i| i.id()).collect();
    found.sort_by_key(|id| Some(*id) != here);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(name: &str) -> Place {
        Place::Host(name.into())
    }

    #[test]
    fn links_say_where_they_come_from() {
        for (text, code, place) in [
            ("abc123", "abc123", Place::Unsaid),
            (" https://discord.gg/abc ", "abc", Place::Discord),
            ("discord.gg/abc", "abc", Place::Discord),
            ("https://discord.com/invite/abc?x=1", "abc", Place::Discord),
            ("https://chat.example.org/invite/abc/", "abc", host("chat.example.org")),
            ("http://127.0.0.1:3230/invite/Ab-1", "Ab-1", host("127.0.0.1:3230")),
            ("CHAT.example.org/invite/abc", "abc", host("chat.example.org")),
        ] {
            assert_eq!(parse(text), Some(Invitation { code: code.into(), place }), "{text}");
        }
        for text in ["", "a", "https://example.org/", "https://discord.com/channels/1", "é à", "/invite/abc"] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn messages_are_searched() {
        let text =
            "Come! (https://discord.gg/abc), <https://chat.example.org/invite/xyz> or discord.gg/abc. abc /invite/";
        let found: Vec<_> = find(text).into_iter().map(|i| (i.code, i.place)).collect();
        assert_eq!(found, [("abc".into(), Place::Discord), ("xyz".into(), host("chat.example.org"))]);
        assert!(find("nothing here, https://example.org/invited/abc").is_empty());
    }
}
