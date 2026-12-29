//! Cuts a long text into several messages that each read well on their own.

use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// One message of a text that was cut.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Part {
    /// What to send.
    pub text: String,
    /// Where it starts in the whole text, and what opens again the blocks cut there.
    start: usize,
    opens: String,
}

impl Part {
    /// The text from this part on, to be written again.
    pub fn onwards(&self, whole: &str) -> String {
        format!("{}{}", self.opens, &whole[self.start..])
    }
}

/// Where a text can be cut, the worst first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Level {
    /// Between two letters.
    Letter,
    Word,
    Sentence,
    Line,
    Paragraph,
}

#[derive(Debug)]
struct Cut {
    level: Level,
    /// One message ends here, the next one starts there: spaces between them are lost.
    end: usize,
    next: usize,
    /// Characters before `end`.
    chars: usize,
}

/// A style or a block of code: when it is cut, it is closed and opened again.
#[derive(Debug)]
struct Span {
    /// Between the marks.
    inside: Range<usize>,
    open: String,
    close: String,
    code: bool,
}

/// Longest first: `**` starts by `*`.
const MARKS: [&str; 7] = ["***", "**", "__", "~~", "||", "*", "_"];
/// Marks of a line, which its end no longer has when it is cut.
const HEADINGS: [&str; 4] = ["-# ", "# ", "## ", "### "];
const QUOTE: &str = "> ";
/// Quotes everything that follows.
const BLOCK_QUOTE: &str = ">>> ";

struct Scanner<'a> {
    text: &'a str,
    at: usize,
    chars: usize,
    cuts: Vec<Cut>,
    spans: Vec<Span>,
    /// Marks without their end so far, and where they are.
    open: Vec<(&'a str, usize)>,
    /// Where the block quote starts.
    quoted: Option<usize>,
}

impl<'a> Scanner<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    /// Goes over something that must stay in one piece.
    fn skip(&mut self, len: usize) {
        self.chars += self.text[self.at..self.at + len].chars().count();
        self.at += len;
        self.cut(Level::Letter, self.at, self.chars);
    }

    fn cut(&mut self, level: Level, end: usize, chars: usize) {
        self.cuts.push(Cut { level, end, next: self.at, chars });
    }

    fn line_start(&self, at: usize) -> usize {
        self.text[..at].rfind('\n').map_or(0, |i| i + 1)
    }

    fn scan(&mut self) {
        while let Some(letter) = self.rest().graphemes(true).next() {
            let rest = self.rest();
            if rest.starts_with(BLOCK_QUOTE) && self.quoted.is_none() && self.line_start(self.at) == self.at {
                self.quoted = Some(self.at);
            }
            // Of several characters: an emoji, whatever its first one means.
            if letter.chars().count() > 1 && !letter.starts_with(char::is_whitespace) {
                self.skip(letter.len());
            } else if letter.starts_with(char::is_whitespace) {
                self.spaces();
            } else if let Some(escaped) = rest.strip_prefix('\\').and_then(|r| r.chars().next())
                && escaped.is_ascii_punctuation()
            {
                self.skip(1 + escaped.len_utf8());
            } else if let Some(whole) = tag(rest).or_else(|| link(rest)) {
                self.skip(whole);
            } else if !(self.code_block() || self.code_span() || self.mark()) {
                self.skip(letter.len());
                // Languages that put no space after a sentence.
                if "。！？".contains(letter) {
                    self.cut(Level::Sentence, self.at, self.chars);
                }
            }
        }
    }

    fn spaces(&mut self) {
        let (end, chars) = (self.at, self.chars);
        let rest = self.rest();
        let run = &rest[..rest.find(|c: char| !c.is_whitespace()).unwrap_or(rest.len())];
        // The indentation of the next line means something.
        let len = run.rfind('\n').map_or(run.len(), |i| i + 1);
        self.at += len;
        self.chars += run[..len].chars().count();
        let level = match run.matches('\n').count() {
            0 if ends_sentence(&self.text[..end]) => Level::Sentence,
            0 => Level::Word,
            1 => Level::Line,
            _ => Level::Paragraph,
        };
        self.cut(level, end, chars);
        if len < run.len() {
            self.skip(run.len() - len);
        }
    }

    /// A block between ``` that has an end. Nothing in it is a mark.
    fn code_block(&mut self) -> bool {
        const FENCE: &str = "```";
        let Some(after) = self.rest().strip_prefix(FENCE) else { return false };
        let Some(len) = after.find(FENCE).filter(|len| *len > 0) else { return false };
        let is_language =
            |l: &&str| l.trim_end_matches('\r').chars().all(|c| c.is_ascii_alphanumeric() || "_+-.#".contains(c));
        let content = &after[..len];
        // Texts from Windows end their lines with `\r\n`.
        let language =
            content.split_once('\n').filter(|(_, code)| !code.is_empty()).map(|(l, _)| l).filter(is_language);
        let line = &self.text[self.line_start(self.at)..self.at];
        let quote = if line.starts_with(QUOTE) { QUOTE } else { "" };
        let start = self.at + FENCE.len() + language.map_or(0, |l| l.len() + 1);
        let end = self.at + FENCE.len() + len;
        self.skip(start - self.at);
        while self.at < end {
            let letter = self.rest().graphemes(true).next().map_or(1, str::len);
            if self.rest().starts_with('\n') || self.rest().starts_with("\r\n") {
                let (at, chars) = (self.at, self.chars);
                self.at += letter;
                self.chars += letter;
                self.cut(Level::Line, at, chars);
            } else {
                let space = self.rest().starts_with(' ');
                self.skip(letter.min(end - self.at));
                if space {
                    self.cut(Level::Word, self.at, self.chars);
                }
            }
        }
        self.skip(FENCE.len());
        self.spans.push(Span {
            inside: start..end,
            open: format!("{quote}{FENCE}{}\n", language.unwrap_or_default().trim_end_matches('\r')),
            close: format!("\n{quote}{FENCE}"),
            code: true,
        });
        true
    }

    /// Between `: whole when it is short.
    fn code_span(&mut self) -> bool {
        const WHOLE: usize = 200;
        let rest = self.rest();
        let ticks = rest.bytes().take_while(|b| *b == b'`').count();
        let Some(len) = rest[ticks..].find(&rest[..ticks]).filter(|len| ticks > 0 && *len > 0) else { return false };
        if len <= WHOLE {
            self.skip(ticks + len + ticks);
            return true;
        }
        let (start, end) = (self.at + ticks, self.at + ticks + len);
        self.skip(ticks);
        while self.at < end {
            if self.rest().starts_with(char::is_whitespace) {
                self.spaces();
            } else {
                let letter = self.rest().graphemes(true).next().map_or(1, str::len);
                self.skip(letter.min(end - self.at));
            }
        }
        self.skip(ticks);
        let mark = rest[..ticks].to_owned();
        self.spans.push(Span { inside: start..end, open: mark.clone(), close: mark, code: false });
        true
    }

    /// The start or the end of a style. One without its end is only text.
    fn mark(&mut self) -> bool {
        let rest = self.rest();
        let Some(mark) = MARKS.into_iter().find(|m| rest.starts_with(m)) else { return false };
        let before = self.text[..self.at].chars().next_back();
        let after = rest[mark.len()..].chars().next();
        let spoiler = mark == "||";
        // In a name such as `snake_case` they mean nothing.
        let joins = |c: Option<char>| mark == "_" && c.is_some_and(char::is_alphanumeric);
        let blank = |c: Option<char>| c.is_none_or(char::is_whitespace);
        let closes = (spoiler || !blank(before)) && !joins(after);
        let opens = after.is_some() && (spoiler || !blank(after)) && !joins(before);
        let at = self.at;
        self.skip(mark.len());
        match self.open.iter().rposition(|(m, _)| *m == mark).filter(|_| closes) {
            Some(index) => {
                let start = self.open[index].1 + mark.len();
                self.open.truncate(index);
                self.spans.push(Span { inside: start..at, open: mark.into(), close: mark.into(), code: false });
            }
            None if opens => self.open.push((mark, at)),
            None => {}
        }
        true
    }
}

/// `<@1>`, `<#1>`, `<:name:1>`, `<t:1:R>`, `</command:1>`, `<https://...>`
fn tag(rest: &str) -> Option<usize> {
    let inner = rest.strip_prefix('<')?;
    let end = inner.find(['>', '<', '\n'])?;
    let known = ["@", "#", ":", "a:", "t:", "id:", "/", "https://", "http://"].iter().any(|p| inner.starts_with(p));
    (known && inner[end..].starts_with('>')).then_some(end + 2)
}

/// `https://...`, or `[words](https://...)`
fn link(rest: &str) -> Option<usize> {
    if let Some(words) = rest.strip_prefix('[') {
        let middle = words.find(['\n', '[', ']']).filter(|i| words[*i..].starts_with("]("))?;
        let address = &words[middle + 2..];
        let end = address.find([')', '\n']).filter(|i| address[*i..].starts_with(')'))?;
        return link(address.trim_start_matches('<')).map(|_| middle + end + 4);
    }
    if !rest.starts_with("https://") && !rest.starts_with("http://") {
        return None;
    }
    let mut address = &rest[..rest.find(|c: char| c.is_whitespace() || "<>".contains(c)).unwrap_or(rest.len())];
    // The style around it goes on after it.
    for mark in ["||", "**", "~~"] {
        address = address.split(mark).next().unwrap_or(address);
    }
    Some(address.trim_end_matches([')', '.', ',', ';', ':', '"', '\'', '*', '_', ']']).len())
}

fn ends_sentence(before: &str) -> bool {
    before.trim_end_matches(['*', '_', '~', '|', '"', '\'', ')', '»', '”', '’']).ends_with(['.', '!', '?', '…', '。'])
}

impl Scanner<'_> {
    /// What to write before a text that starts at `at`, and after one that ends there.
    fn around(&self, at: usize) -> (String, String) {
        let (mut opens, mut closes) = (String::new(), String::new());
        let quoted = self.quoted.is_some_and(|q| q + BLOCK_QUOTE.len() <= at);
        if quoted {
            opens.push_str(BLOCK_QUOTE);
        }
        let around = || self.spans.iter().filter(|s| s.inside.contains(&at));
        if !around().any(|s| s.code) {
            let mut line = &self.text[self.line_start(at)..at];
            if let Some(after) = line.strip_prefix(QUOTE).filter(|_| !quoted) {
                opens.push_str(QUOTE);
                line = after;
            }
            opens.push_str(HEADINGS.into_iter().find(|h| line.starts_with(h)).unwrap_or_default());
        }
        for span in around() {
            opens.push_str(&span.open);
            closes.insert_str(0, &span.close);
        }
        (opens, closes)
    }

    /// Whether a cut would leave nothing between the marks of a style.
    fn empties(&self, cut: &Cut) -> bool {
        self.spans.iter().any(|s| {
            // The marks themselves are not to be cut from what they hold.
            let (from, to) = (s.inside.start, s.inside.end);
            let first = cut.next >= from && cut.end <= to && self.text[from..cut.end.max(from)].trim().is_empty();
            let last = cut.end <= to && cut.next >= from && self.text[cut.next.min(to)..to].trim().is_empty();
            first || last
        })
    }
}

/// Cuts a text for messages of `limit` characters: between paragraphs, else lines, else
/// sentences, else words. Never inside a letter, a mention, an emoji or a link, unless one
/// alone is longer than a message. Styles, quotes and blocks of code go on from one to the next.
pub fn split(text: &str, limit: usize) -> Vec<Part> {
    let mut scanner =
        Scanner { text, at: 0, chars: 0, cuts: Vec::new(), spans: Vec::new(), open: Vec::new(), quoted: None };
    scanner.scan();
    // The outermost first, as they have to be opened.
    scanner.spans.sort_by_key(|s| (s.inside.start, std::cmp::Reverse(s.inside.end)));
    let total = scanner.chars;
    let mut parts = Vec::new();
    let (mut start, mut passed, mut opens) = (0, 0, String::new());
    // The first cut that may come after `start`.
    let mut from = 0;
    loop {
        let own = opens.chars().count();
        if own + total - passed <= limit || limit == 0 {
            let body = &text[start..];
            if !body.trim().is_empty() || parts.is_empty() {
                parts.push(Part { text: format!("{opens}{body}"), start, opens });
            }
            return parts;
        }
        let fits = |cut: &&Cut| {
            let size = own + cut.chars.saturating_sub(passed);
            cut.end > start
                && size <= limit
                && !text[start..cut.end].trim().is_empty()
                && !scanner.empties(cut)
                && size + scanner.around(cut.end).1.chars().count() <= limit
        };
        let near = scanner.cuts[from..].iter().take_while(|c| c.chars < passed + limit + 1).count();
        let near = &scanner.cuts[from..from + near];
        // A message half empty is no better than a sentence cut in two.
        let full = |cut: &&Cut| 2 * (cut.chars.saturating_sub(passed) + own) >= limit;
        let best = |level: Level, enough: &dyn Fn(&&Cut) -> bool| {
            near.iter().rev().filter(|c| c.level == level).filter(enough).find(fits)
        };
        let levels = [Level::Paragraph, Level::Line, Level::Sentence, Level::Word];
        let found = levels
            .into_iter()
            .find_map(|l| best(l, &full))
            .or_else(|| near.iter().rev().filter(|c| c.level > Level::Letter).find(fits))
            .or_else(|| best(Level::Letter, &|_| true));
        let (end, next, closes, again) = match found {
            Some(cut) => (cut.end, cut.next, scanner.around(cut.end).1, scanner.around(cut.next).0),
            // Something longer than a message, or marks longer than what they hold.
            None => {
                opens.clear();
                let end = hard_cut(&text[start..], limit) + start;
                (end, end, String::new(), String::new())
            }
        };
        parts.push(Part { text: format!("{opens}{}{closes}", &text[start..end]), start, opens });
        passed += text[start..next].chars().count();
        (start, opens) = (next, again);
        from += scanner.cuts[from..].iter().take_while(|c| c.end <= start).count();
    }
}

/// As many whole letters as possible, at least one character.
fn hard_cut(text: &str, limit: usize) -> usize {
    let most = text.char_indices().nth(limit).map_or(text.len(), |(i, _)| i);
    let whole = text.grapheme_indices(true).map(|(i, g)| i + g.len()).take_while(|end| *end <= most).last();
    whole.unwrap_or(most)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(text: &str, limit: usize) -> Vec<String> {
        let parts = split(text, limit);
        for part in &parts {
            assert!(part.text.chars().count() <= limit, "{} > {limit}: {:?}", part.text.chars().count(), part.text);
        }
        parts.into_iter().map(|p| p.text).collect()
    }

    #[test]
    fn a_short_text_stays_whole() {
        assert_eq!(texts("hello", 10), ["hello"]);
        assert_eq!(texts("", 10), [""]);
        assert_eq!(texts("**0123456**", 11), ["**0123456**"]);
    }

    #[test]
    fn cuts_where_it_reads_best() {
        assert_eq!(texts("aaaa bbbb cccc", 10), ["aaaa bbbb", "cccc"]);
        assert_eq!(texts("One line.\nTwo two\n\nThree. Four five", 25), ["One line.\nTwo two", "Three. Four five"]);
        assert_eq!(
            texts("One line here\nTwo. Three four", 20),
            ["One line here", "Two. Three four"],
            "not after a word"
        );
        assert_eq!(texts("Hello you. How are you", 15), ["Hello you.", "How are you"]);
        assert_eq!(texts("你好吗朋友。我很好谢谢你", 8), ["你好吗朋友。", "我很好谢谢你"]);
        // The first paragraph alone would leave most of the message empty.
        assert_eq!(texts("Hi\n\nseveral words are here", 20), ["Hi\n\nseveral words", "are here"]);
        assert_eq!(texts("- one\n  - two\n  - three", 14), ["- one\n  - two", "  - three"], "indentation stays");
    }

    #[test]
    fn letters_mentions_emoji_and_links_stay_whole() {
        assert_eq!(texts(&"é".repeat(25), 10).len(), 3);
        let family = "👨‍👩‍👧";
        assert_eq!(texts(&family.repeat(4), 12), [family.repeat(2), family.repeat(2)]);
        assert_eq!(texts("e\u{301}e\u{301}e\u{301}", 3), ["e\u{301}", "e\u{301}", "e\u{301}"]);
        assert_eq!(texts("abcdefgh<@123456>", 12), ["abcdefgh", "<@123456>"]);
        assert_eq!(texts("abcdefgh<a:wave:12>x", 13), ["abcdefgh", "<a:wave:12>x"]);
        assert_eq!(texts("abc.https://a.b/c_d_e", 18), ["abc.", "https://a.b/c_d_e"]);
        assert_eq!(texts("see [two words](https://a.b) x", 27), ["see", "[two words](https://a.b) x"]);
        assert_eq!(texts("abcdef `two words` x", 14), ["abcdef", "`two words` x"]);
        // Nothing else to do with one longer than a message.
        assert_eq!(texts(&format!("https://a.b/{}", "x".repeat(20)), 16).concat().len(), 32);
    }

    #[test]
    fn code_is_closed_and_opened_again_with_its_language() {
        let code = "Look:\n```rust\nfn a() {\n    b();\n}\nfn c() {}\n```\nDone";
        assert_eq!(texts(code, 36), ["Look:\n```rust\nfn a() {\n    b();\n```", "```rust\n}\nfn c() {}\n```\nDone"]);
        assert_eq!(texts("```\none two\nthree\n```", 18), ["```\none two\n```", "```\nthree\n```"]);
        assert_eq!(texts("> ```\n> one\n> two\n> ```", 18), ["> ```\n> one\n> ```", "> ```\n> two\n> ```"]);
        // As the clipboard of Windows gives it.
        let windows = texts("```rust\r\none two\r\nthree four\r\nfive\r\n```", 32);
        assert_eq!(windows, ["```rust\r\none two\r\nthree four\n```", "```rust\nfive\r\n```"]);
        // Without its end it is not code.
        assert_eq!(texts("```rust\none\ntwo", 12), ["```rust\none", "two"]);
    }

    #[test]
    fn styles_and_quotes_go_on() {
        assert_eq!(texts("**bold words here**", 14), ["**bold words**", "**here**"]);
        assert_eq!(texts("||a secret _of mine_ ok||", 16), ["||a secret||", "||_of mine_ ok||"]);
        assert_eq!(texts("||some _nested words_||", 16), ["||some||", "||_nested_||", "||_words_||"]);
        assert_eq!(texts("> quoted words\nso", 13), ["> quoted", "> words\nso"]);
        assert_eq!(texts(">>> one two\nthree four", 14), [">>> one two", ">>> three four"]);
        assert_eq!(texts("# A long title", 9), ["# A long", "# title"]);
        // Neither of these is a style.
        assert_eq!(texts("snake_case and_more here", 14), ["snake_case", "and_more here"]);
        assert_eq!(texts("2 * 3 and 4 * 5", 8), ["2 * 3", "and 4 *", "5"]);
        assert_eq!(texts(r"\*\*one two\*\*", 9), [r"\*\*one", r"two\*\*"]);
    }

    #[test]
    fn what_is_left_can_be_written_again() {
        let text = "one ||two three four|| five";
        let parts = split(text, 13);
        assert_eq!(parts[0].onwards(text), text);
        let sent: Vec<_> = parts.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(sent, ["one ||two||", "||three||", "||four|| five"]);
        assert_eq!(parts[2].onwards(text), "||four|| five");
        let again: Vec<_> = split(&parts[1].onwards(text), 13).into_iter().map(|p| p.text).collect();
        assert_eq!(again, parts[1..].iter().map(|p| p.text.clone()).collect::<Vec<_>>());
    }

    /// Whatever is written, nothing is too long, nothing is lost and it ends.
    #[test]
    fn nothing_is_lost_whatever_the_text() {
        let pieces = [
            "word ",
            "**",
            "*",
            "_",
            "||",
            "```",
            "```rs\n",
            "\n",
            "\n\n",
            "> ",
            ">>> ",
            "`",
            "<@12>",
            "👨‍👩‍👧",
            "é",
            ". ",
            "https://a.b/c ",
            "\\",
            "[a](https://b.c)",
            "# ",
            "    ",
            "long-long-long-word",
            "~~",
            "\r\n",
            "，。",
        ];
        let mut seed = 7u64;
        for round in 0..3000 {
            let mut text = String::new();
            for _ in 0..40 {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                text.push_str(pieces[(seed >> 33) as usize % pieces.len()]);
            }
            let limit = 12 + round % 60;
            let parts = split(&text, limit);
            let letters = |t: &str| t.chars().filter(|c| c.is_alphabetic()).collect::<String>();
            let sent: String = parts.iter().map(|p| p.text.strip_prefix(&p.opens).unwrap()).collect();
            assert_eq!(letters(&sent), letters(&text), "{limit} {text:?}");
            for part in &parts {
                assert!(part.text.chars().count() <= limit, "{limit} {text:?}\n{part:?}");
                assert!(text.trim().is_empty() || !part.text.trim().is_empty(), "{limit} {text:?}\n{parts:?}");
            }
        }
    }
}
