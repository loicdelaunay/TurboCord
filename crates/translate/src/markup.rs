//! What must come out of a message as it went in: mentions, emoji, links, code and the
//! signs of Markdown. Only the words between them are translated.
//!
//! A sentence is given whole to the engine, with a number in brackets for each thing to
//! keep, which it copies well: "Say hi to [1]". When something got lost on the way, the
//! parts that have a style are translated apart from the rest, and as a last resort each
//! group of words, less well but around what did not move.

/// Signs that open and close a style.
const MARKS: [&str; 7] = ["***", "**", "*", "__", "_", "~~", "||"];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Piece<'a> {
    Words(&'a str),
    /// Comes out as it is.
    Kept(&'a str),
    /// Of a style: stays around the same words.
    Mark(&'a str),
}

impl<'a> Piece<'a> {
    fn text(self) -> &'a str {
        match self {
            Self::Words(t) | Self::Kept(t) | Self::Mark(t) => t,
        }
    }

    /// Whether there is something to translate.
    fn speaks(self) -> bool {
        matches!(self, Self::Words(w) if w.chars().any(char::is_alphabetic))
    }
}

/// Translates a message with `sentence`, which gets one at a time. Common nouns have a
/// capital in German: `capitals` leaves them alone.
pub(crate) fn translate<E>(
    message: &str,
    capitals: bool,
    sentence: &mut impl FnMut(&str) -> Result<String, E>,
) -> Result<String, E> {
    let mut work = Work { capitals, sentence };
    let mut out = String::with_capacity(message.len() + message.len() / 4);
    for pieces in sentences(message) {
        // Japanese and Chinese have no space between sentences, others do.
        if out.ends_with(['.', '!', '?']) && pieces.iter().any(|p| p.speaks()) {
            out.push(' ');
        }
        out.push_str(&work.pieces(&pieces, false)?);
    }
    Ok(out)
}

struct Work<'f, F> {
    capitals: bool,
    sentence: &'f mut F,
}

impl<E, F: FnMut(&str) -> Result<String, E>> Work<'_, F> {
    /// `within` a sentence, whose first letter is somewhere else.
    fn pieces(&mut self, pieces: &[Piece], within: bool) -> Result<String, E> {
        let text = |pieces: &[Piece]| pieces.iter().map(|p| p.text()).collect::<String>();
        let ends = pieces.iter().position(|p| p.speaks()).zip(pieces.iter().rposition(|p| p.speaks()));
        let Some((first, last)) = ends else { return Ok(text(pieces)) };
        let inside = &pieces[first..=last];
        let translated = match self.whole(inside, within)? {
            Some(translated) => translated,
            None => match self.styles_apart(inside, within)? {
                Some(translated) => translated,
                None => {
                    let mut all = String::new();
                    for (i, piece) in inside.iter().enumerate() {
                        if piece.speaks() {
                            all.push_str(&self.around(piece.text(), within || i > 0)?);
                        } else {
                            all.push_str(piece.text());
                        }
                    }
                    all
                }
            },
        };
        Ok(text(&pieces[..first]) + &translated + &text(&pieces[last + 1..]))
    }

    /// Translates what is between the spaces at both ends, and puts them back.
    fn around(&mut self, text: &str, within: bool) -> Result<String, E> {
        let core = text.trim();
        let start = text.len() - text.trim_start().len();
        let translated = (self.sentence)(core)?;
        let translated = if translated.trim().is_empty() { core } else { translated.trim() };
        // The engine takes any words for a sentence, and gives them a capital.
        let mut letters = translated.chars();
        let lower = match (core.chars().next(), letters.next(), letters.next()) {
            (Some(was), Some(is), next) if within && !self.capitals => {
                was.is_lowercase() && is.is_uppercase() && next.is_some_and(char::is_lowercase)
            }
            _ => false,
        };
        let translated = if lower {
            let first = translated.chars().next().map_or(0, char::len_utf8);
            translated[..first].to_lowercase() + &translated[first..]
        } else {
            translated.to_owned()
        };
        Ok(format!("{}{translated}{}", &text[..start], &text[start + core.len()..]))
    }

    /// The sentence in one go, `None` when what had to be kept was not.
    fn whole(&mut self, pieces: &[Piece], within: bool) -> Result<Option<String>, E> {
        let mut kept = Vec::new();
        let mut given = String::new();
        for piece in pieces {
            match piece {
                Piece::Kept(text) => {
                    kept.push(*text);
                    given.push_str(&format!("[{}]", kept.len()));
                }
                other => given.push_str(other.text()),
            }
        }
        let translated = self.around(&given, within)?;
        if pieces.len() == 1 {
            return Ok(Some(translated));
        }
        let result = inline(&translated);
        Ok(if marks(pieces) == marks(&result) { restore(&result, &kept) } else { None })
    }

    /// The sentence with `[1]` for each part that has a style, which is translated on its
    /// own. `None` when there is none, or when one of them was lost.
    fn styles_apart(&mut self, pieces: &[Piece], within: bool) -> Result<Option<String>, E> {
        let mut kept = Vec::new();
        let mut given = String::new();
        let mut rest = pieces;
        let mut styled = false;
        while let Some((piece, after)) = rest.split_first() {
            rest = after;
            let part = match piece {
                Piece::Words(words) => {
                    given.push_str(words);
                    continue;
                }
                Piece::Kept(text) if *text != "[" => (*text).to_owned(),
                // A style, or the words of a link.
                open => {
                    let closes = |p: &Piece| p == open || *open == Piece::Kept("[") && p.text().starts_with("](");
                    let Some(end) = after.iter().position(closes) else { return Ok(None) };
                    styled = true;
                    rest = &after[end + 1..];
                    open.text().to_owned() + &self.pieces(&after[..end], true)? + after[end].text()
                }
            };
            kept.push(part);
            given.push_str(&format!("[{}]", kept.len()));
        }
        if !styled || !Piece::Words(&given).speaks() {
            return Ok(None);
        }
        let translated = self.around(&given, within)?;
        let kept: Vec<_> = kept.iter().map(String::as_str).collect();
        Ok(restore(&inline(&translated), &kept))
    }
}

/// Puts back what the numbers stand for. `None` unless each is there once, without
/// anything that was not.
fn restore(pieces: &[Piece], kept: &[&str]) -> Option<String> {
    let mut left: Vec<_> = kept.iter().map(Some).collect();
    let mut out = String::new();
    for piece in pieces {
        match piece {
            Piece::Kept(text) => {
                let number: usize = text.strip_prefix('[')?.strip_suffix(']')?.parse().ok()?;
                out.push_str(left.get_mut(number.checked_sub(1)?)?.take()?);
            }
            other => out.push_str(other.text()),
        }
    }
    left.iter().all(Option::is_none).then_some(out)
}

/// The signs in order, with whether each touches the words it is about: `** so**` is not
/// a style any more.
fn marks<'a>(pieces: &[Piece<'a>]) -> Vec<(&'a str, bool)> {
    let mut open = Vec::new();
    let mut found = Vec::new();
    for (i, piece) in pieces.iter().enumerate() {
        let Piece::Mark(mark) = piece else { continue };
        let closes = open.last() == Some(mark);
        let neighbour = if closes { i.checked_sub(1) } else { Some(i + 1) };
        let neighbour = neighbour.and_then(|n| pieces.get(n)).map_or("", |p| p.text());
        let apart = if closes { neighbour.ends_with(' ') } else { neighbour.starts_with(' ') };
        if closes {
            _ = open.pop()
        } else {
            open.push(mark)
        }
        found.push((*mark, !apart));
    }
    found
}

/// Only what someone wrote in a language, to tell which one.
pub(crate) fn words(message: &str) -> String {
    let mut out = String::new();
    for piece in sentences(message).into_iter().flatten().filter(|p| p.speaks()) {
        out.push_str(piece.text());
        out.push(' ');
    }
    out
}

/// The message in the order it is written, one sentence at a time.
fn sentences(message: &str) -> Vec<Vec<Piece<'_>>> {
    let mut out = Vec::new();
    let mut rest = message;
    while let Some(start) = rest.find("```") {
        let Some(len) = rest[start + 3..].find("```").map(|end| end + 6) else { break };
        lines(&rest[..start], &mut out);
        out.push(vec![Piece::Kept(&rest[start..start + len])]);
        rest = &rest[start + len..];
    }
    lines(rest, &mut out);
    out
}

fn lines<'a>(text: &'a str, out: &mut Vec<Vec<Piece<'a>>>) {
    for line in text.split_inclusive('\n') {
        let start = line.len() - after_prefix(line).len();
        if start > 0 {
            out.push(vec![Piece::Kept(&line[..start])]);
        }
        let mut current = Vec::new();
        for piece in inline(&line[start..]) {
            let Piece::Words(mut words) = piece else {
                current.push(piece);
                continue;
            };
            while let Some(end) = sentence_end(words) {
                current.push(Piece::Words(&words[..end]));
                out.push(std::mem::take(&mut current));
                words = &words[end..];
            }
            if !words.is_empty() {
                current.push(Piece::Words(words));
            }
        }
        if !current.is_empty() {
            out.push(current);
        }
    }
}

/// Without the signs of a quote, a title or a list.
fn after_prefix(line: &str) -> &str {
    let mut rest = line.trim_start();
    loop {
        let signs = ["> ", ">>> ", "-# ", "# ", "## ", "### ", "- ", "* ", "+ "];
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let after = match signs.iter().find_map(|s| rest.strip_prefix(s)) {
            Some(after) => after,
            None if digits > 0 => match rest[digits..].strip_prefix(". ") {
                Some(after) => after,
                None => return rest,
            },
            None => return rest,
        };
        rest = after.trim_start();
    }
}

/// Where the next sentence starts, if there is one.
fn sentence_end(words: &str) -> Option<usize> {
    let mut before = "";
    for (i, c) in words.char_indices() {
        let end = i + c.len_utf8();
        let rest = &words[end..];
        let ends = match c {
            '。' | '！' | '？' | '｡' => true,
            '.' | '!' | '?' | '…' => {
                let next = rest.trim_start().chars().next();
                // Not after an initial or an abbreviation, as far as one can tell.
                let short = c == '.' && before.chars().rev().take_while(|c| c.is_alphanumeric()).count() < 2;
                rest.starts_with(char::is_whitespace) && !short && next.is_some_and(|n| !n.is_lowercase())
            }
            _ => false,
        };
        if ends && !rest.trim().is_empty() {
            return Some(end + rest.len() - rest.trim_start().len());
        }
        before = &words[..end];
    }
    None
}

fn is_emoji(c: char) -> bool {
    matches!(c as u32,
        0x1F000..=0x1FAFF | 0x2190..=0x21FF | 0x2300..=0x23FF | 0x2600..=0x27BF | 0x2B00..=0x2BFF
        | 0xFE0F | 0x200D | 0x20E3 | 0xE0020..=0xE007F)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Cuts a line into its pieces, which together are the whole of it.
fn inline(line: &str) -> Vec<Piece<'_>> {
    let mut pieces = Vec::new();
    // Of the words being read.
    let mut from = 0;
    let mut at = 0;
    while let Some(c) = line[at..].chars().next() {
        let rest = &line[at..];
        let known = match kept(rest) {
            0 => mark(line, at).map(Piece::Mark),
            len => Some(Piece::Kept(&rest[..len])),
        };
        let Some(piece) = known else {
            // A whole word at once: what looks like a sign inside of it is not one.
            let word = &rest[..rest.find(|c| !is_word(c)).unwrap_or(rest.len())];
            if word.trim_matches('_').contains('_') {
                // A name such as `snake_case`.
                if from < at {
                    pieces.push(Piece::Words(&line[from..at]));
                }
                pieces.push(Piece::Kept(word));
                at += word.len();
                from = at;
            } else {
                // The signs after it may close a style.
                at += match word.trim_end_matches('_').len() {
                    0 => word.len().max(c.len_utf8()),
                    len => len,
                };
            }
            continue;
        };
        if from < at {
            pieces.push(Piece::Words(&line[from..at]));
        }
        pieces.push(piece);
        at += piece.text().len();
        from = at;
    }
    if from < line.len() {
        pieces.push(Piece::Words(&line[from..]));
    }
    pieces
}

/// The length of what must be kept, at the start of `rest`.
fn kept(rest: &str) -> usize {
    let until = |end: &str| rest[1..].find(end).map_or(0, |i| i + 1 + end.len());
    let run = |start: usize, f: fn(char) -> bool| rest[start..].find(|c| !f(c)).unwrap_or(rest.len() - start);
    let Some(first) = rest.chars().next() else { return 0 };
    match first {
        '\\' => rest[1..].chars().next().filter(char::is_ascii_punctuation).map_or(0, |c| 1 + c.len_utf8()),
        '`' => {
            let ticks = run(0, |c| c == '`');
            rest[ticks..].find(&rest[..ticks]).map_or(ticks, |i| i + 2 * ticks)
        }
        '<' => {
            let len = until(">");
            let known = ["@", "#", ":", "a:", "t:", "/", "id:", "http://", "https://"];
            let tag = known.iter().any(|k| rest[1..].starts_with(k));
            if tag && !rest[..len].contains(char::is_whitespace) { len } else { 0 }
        }
        'h' if rest.starts_with("http://") || rest.starts_with("https://") => {
            let end = run(0, |c| !c.is_whitespace() && !matches!(c, '<' | '>' | '|' | '*'));
            rest[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', '\'', '"']).len()
        }
        // Someone, or a channel, by name.
        '@' | '#' => match run(1, is_word) {
            0 => 0,
            len => 1 + len,
        },
        ':' => {
            let len = run(1, |c| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-'));
            if len > 1 && rest[1 + len..].starts_with(':') { len + 2 } else { 0 }
        }
        // `[words](address)`: only the words are not kept.
        '[' => match run(1, |c| c.is_ascii_digit()) {
            digits if digits > 0 && rest[1 + digits..].starts_with(']') => digits + 2,
            _ => usize::from(rest.find("](http").is_some_and(|link| rest.find(']') == Some(link))),
        },
        ']' if rest.starts_with("](http") => until(")"),
        c if is_emoji(c) => run(0, is_emoji),
        _ => 0,
    }
}

/// A sign of style at `at`, which touches something on one side at least.
fn mark(line: &str, at: usize) -> Option<&'static str> {
    let mark = MARKS.into_iter().find(|m| line[at..].starts_with(m))?;
    let before = line[..at].chars().next_back();
    let after = line[at + mark.len()..].chars().next();
    let blank = |c: Option<char>| c.is_none_or(char::is_whitespace);
    let inside = mark.starts_with('_') && before.is_some_and(is_word) && after.is_some_and(is_word);
    (!inside && !(blank(before) && blank(after))).then_some(mark)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An engine that shouts, and what it was given.
    fn shout(message: &str) -> (String, Vec<String>) {
        let mut given = Vec::new();
        let mut engine = |s: &str| {
            given.push(s.to_owned());
            Ok::<_, ()>(s.to_uppercase())
        };
        (translate(message, false, &mut engine).unwrap(), given)
    }

    #[test]
    fn only_the_words_change() {
        for (message, expected) in [
            ("salut <@12> et <@&3>, voir <#4> !", "SALUT <@12> ET <@&3>, VOIR <#4> !"),
            ("<:ok:1> bien <a:run:22>", "<:ok:1> BIEN <a:run:22>"),
            ("voir https://a.b/c_d?x=y_z, puis dis", "VOIR https://a.b/c_d?x=y_z, PUIS DIS"),
            ("lance `rm -rf x` ici", "LANCE `rm -rf x` ICI"),
            ("```rs\nlet a = b;\n```\nvoila", "```rs\nlet a = b;\n```\nVOILA"),
            ("oui 😀👍🏽 non", "OUI 😀👍🏽 NON"),
            ("dis :wave: a @everyone et @Zoé", "DIS :wave: A @everyone ET @Zoé"),
            ("un **mot** et *deux* ~~trois~~ ||quatre||", "UN **MOT** ET *DEUX* ~~TROIS~~ ||QUATRE||"),
            ("lis [ce lien](https://a.b/c) vite", "LIS [CE LIEN](https://a.b/c) VITE"),
            ("> cite\n- un\n1. deux\n-# petit\n", "> CITE\n- UN\n1. DEUX\n-# PETIT\n"),
            ("la variable mon_nom_x vaut a", "LA VARIABLE mon_nom_x VAUT A"),
            ("fin <t:123:R> \\* ok", "FIN <t:123:R> \\* OK"),
            ("3 * 4 < 5 et 6 > 2", "3 * 4 < 5 ET 6 > 2"),
            ("😀 123 !", "😀 123 !"),
            ("", ""),
        ] {
            assert_eq!(shout(message).0, expected);
        }
    }

    #[test]
    fn a_sentence_is_given_whole() {
        assert_eq!(shout("va voir <@1> avec <@2> !").1, ["va voir [1] avec"]);
        assert_eq!(shout("Un. Deux ! Trois ? et quatre").1, ["Un.", "Deux !", "Trois ? et quatre"]);
        assert_eq!(
            shout("M. Dupont dort. La v1.2 marche, etc. et voila").1,
            ["M. Dupont dort.", "La v1.2 marche, etc. et voila"]
        );
        assert_eq!(shout("今日は。元気？").1, ["今日は。", "元気？"]);
        assert_eq!(shout("**tout** le [3] **monde**").1, ["tout** le [1] **monde"]);
    }

    #[test]
    fn what_the_engine_loses_is_put_back() {
        // It drops what is in brackets, repeats it, or moves the stars.
        let broken: [fn(&str) -> String; 5] = [
            |s| s.replace("[1]", ""),
            |s| s.replace("[1]", "[1] [1]"),
            |s| s.replace("[1]", "[7]"),
            |s| s.replace("**", "** "),
            |s| s.replace("**", ""),
        ];
        for break_it in broken {
            let mut engine = |s: &str| Ok::<_, ()>(break_it(s).to_uppercase());
            let out = translate("dis **bien** a <@1> que oui", false, &mut engine).unwrap();
            assert_eq!(out, "DIS **BIEN** A <@1> QUE OUI");
        }
        // It loses the style, not the numbers: the rest of the sentence stays together.
        let mut given = Vec::new();
        let mut engine = |s: &str| {
            given.push(s.to_owned());
            let s = s.replace("**", "");
            Ok::<_, ()>(s[..1].to_uppercase() + &s[1..])
        };
        let out = translate("dis **bien** a <@1> que oui", false, &mut engine).unwrap();
        assert_eq!(out, "Dis **bien** a <@1> que oui");
        assert_eq!(given[1..], ["bien", "dis [1] a [2] que oui"]);
        let out = translate("lis [ce lien](https://a.b) vite", false, &mut |s: &str| {
            Ok::<_, ()>(s.replace("[1]ce lien[2]", "ce lien [1]"))
        });
        assert_eq!(out.unwrap(), "lis [ce lien](https://a.b) vite");
        // Moving is what translating does.
        let mut engine = |s: &str| Ok::<_, ()>(if s.contains("[1]") { "que oui a [1]".into() } else { s.to_owned() });
        assert_eq!(translate("dis a <@1> que oui", false, &mut engine).unwrap(), "que oui a <@1>");
        // Sentences of a language without spaces.
        let mut engine = |s: &str| Ok::<_, ()>(if s == "今日は。" { "Hi." } else { "Well?" }.to_owned());
        assert_eq!(translate("今日は。元気？", false, &mut engine).unwrap(), "Hi. Well?");
        // Nothing at all: the original is better than a hole.
        assert_eq!(translate("dis", false, &mut |_: &str| Ok::<_, ()>(String::new())).unwrap(), "dis");
    }

    #[test]
    fn detection_only_sees_words() {
        assert_eq!(words("<@12> **salut** `let a` https://a.b/hello 12").trim(), "salut");
    }

    /// Whatever a stranger writes, nothing is lost and nothing panics.
    #[test]
    fn any_text_comes_back_whole() {
        const BITS: [&str; 34] = [
            "a", "é", " ", "\n", "*", "**", "_", "__", "~~", "||", "`", "```", "<", ">", "@", "#", ":", "[", "]", "(",
            ")", "](http", "\\", "😀", "\u{200D}", ".", "!", "。", "1", "http://", "<@1>", "x_y", "\u{301}", "- ",
        ];
        let mut seed = 1_u64;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % n
        };
        for _ in 0..20_000 {
            let text: String = (0..next(14)).map(|_| BITS[next(BITS.len())]).collect();
            let joined: String = sentences(&text).into_iter().flatten().map(Piece::text).collect();
            assert_eq!(joined, text);
            let same = translate(&text, false, &mut |s: &str| Ok::<_, ()>(s.to_owned())).unwrap();
            assert_eq!(same, text);
        }
        // Not in a time that grows with the square of the length.
        for bit in BITS {
            let start = std::time::Instant::now();
            sentences(&bit.repeat(4000));
            assert!(start.elapsed().as_millis() < 2000, "{bit:?}");
        }
    }
}
