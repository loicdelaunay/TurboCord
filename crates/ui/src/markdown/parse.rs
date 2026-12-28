use super::{Block, Document, Inline, Item, Kind, Run, Style, TimeStyle};
use crate::emoji;
use std::collections::HashMap;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// Above this many emoji, a message of emoji only is shown at the text's size.
const MAX_JUMBO: usize = 30;
const MAX_DEPTH: usize = 10;
const FENCE: &str = "```";

/// Parses the content of a message.
pub fn parse(source: &str) -> Document {
    let blocks = blocks(source, true);
    let jumbo = matches!(blocks.as_slice(), [Block::Paragraph(inline)] if is_jumbo(inline));
    Document { blocks, jumbo }
}

/// Parses text where only inline styles apply: embed titles, topics, previews.
pub fn parse_inline(source: &str) -> Inline {
    Parser::new(source, true).run()
}

fn is_jumbo(inline: &Inline) -> bool {
    let mut count = 0;
    let only_emoji = inline.iter().all(|(range, run)| match run.kind {
        Kind::Emoji { .. } | Kind::Unicode => {
            count += 1;
            true
        }
        Kind::Text => inline.text[range].trim().is_empty(),
        _ => false,
    });
    only_emoji && (1..=MAX_JUMBO).contains(&count)
}

// ---- Blocks -----------------------------------------------------------------

fn blocks(source: &str, quotes: bool) -> Vec<Block> {
    let mut out = Vec::new();
    // Consecutive ordinary lines, as a range of `source`.
    let mut paragraph: Option<Range<usize>> = None;
    let mut fences = source.contains(FENCE);
    let mut pos = 0;
    while pos < source.len() {
        let end = source[pos..].find('\n').map_or(source.len(), |i| pos + i);
        let mut next = (end + 1).min(source.len());
        let line = &source[pos..end];

        if quotes && let Some(rest) = line.strip_prefix(">>> ") {
            flush(source, &mut paragraph, &mut out);
            out.push(Block::Quote(blocks(&source[end - rest.len()..], false)));
            break;
        }
        if quotes && line.starts_with("> ") {
            flush(source, &mut paragraph, &mut out);
            let mut quoted = String::new();
            while let Some(rest) = source[pos..].strip_prefix("> ") {
                let end = rest.find('\n').map_or(rest.len(), |i| i + 1);
                quoted.push_str(&rest[..end]);
                pos += 2 + end;
            }
            out.push(Block::Quote(blocks(quoted.strip_suffix('\n').unwrap_or(&quoted), false)));
            continue;
        }
        if fences && let Some(open) = line.find(FENCE) {
            let body = pos + open + FENCE.len();
            // Without a closing fence here there is none further either.
            let Some(len) = source[body..].find(FENCE) else {
                fences = false;
                continue;
            };
            if let Some(code) = code_block(&source[body..body + len]) {
                let start = paragraph.map_or(pos, |p| p.start);
                paragraph = (start < pos + open).then_some(start..pos + open);
                flush(source, &mut paragraph, &mut out);
                out.push(code);
                pos = body + len + FENCE.len();
                pos += usize::from(source[pos..].starts_with('\n'));
                continue;
            }
        }
        if let Some(block) = heading(line) {
            flush(source, &mut paragraph, &mut out);
            out.push(block);
        } else if let Some((depth, number, content)) = list_item(line) {
            flush(source, &mut paragraph, &mut out);
            let mut content = content.to_owned();
            // Indented lines below continue the item.
            while let Some(line) = source.get(next..).and_then(|s| s.lines().next())
                && line.starts_with("  ")
                && !line.trim().is_empty()
                && list_item(line).is_none()
                && !(fences && line.contains(FENCE))
            {
                content.push('\n');
                content.push_str(line.trim());
                next = (next + line.len() + 1).min(source.len());
            }
            push_item(Item { depth, number, content: Parser::new(&content, true).run() }, &mut out);
        } else {
            paragraph = Some(paragraph.map_or(pos, |p| p.start)..end);
        }
        pos = next;
    }
    flush(source, &mut paragraph, &mut out);
    out
}

fn flush(source: &str, paragraph: &mut Option<Range<usize>>, out: &mut Vec<Block>) {
    if let Some(range) = paragraph.take() {
        let text = source[range].trim_matches('\n');
        if !text.is_empty() {
            out.push(Block::Paragraph(Parser::new(text, true).run()));
        }
    }
}

/// `None` when there is nothing to show, in which case the fences are text.
fn code_block(body: &str) -> Option<Block> {
    let is_lang = |l: &&str| !l.is_empty() && l.bytes().all(|b| b.is_ascii_alphanumeric() || b"_+-.#".contains(&b));
    let (lang, text) = match body.split_once('\n') {
        Some((first, rest)) if is_lang(&first) => (Some(first), rest),
        _ => (None, body),
    };
    let text = text.trim_start_matches('\n').trim_end_matches('\n');
    (!text.trim().is_empty())
        .then(|| Block::Code { lang: lang.map(|l| l.to_ascii_lowercase().into()), text: text.to_owned().into() })
}

fn heading(line: &str) -> Option<Block> {
    let content = |rest: &str| {
        let rest = rest.trim();
        (!rest.is_empty()).then(|| Parser::new(rest, true).run())
    };
    if let Some(rest) = line.strip_prefix("-# ") {
        return content(rest).map(Block::Subtext);
    }
    (1..=3).zip(["# ", "## ", "### "]).find_map(|(level, prefix)| {
        line.strip_prefix(prefix).and_then(content).map(|inline| Block::Heading(level, inline))
    })
}

/// Depth, number and content.
fn list_item(line: &str) -> Option<(u8, Option<u64>, &str)> {
    let rest = line.trim_start_matches(' ');
    let depth = ((line.len() - rest.len()) / 2).min(MAX_DEPTH) as u8;
    let (number, content) = if let Some(content) = rest.strip_prefix("- ").or_else(|| rest.strip_prefix("* ")) {
        (None, content)
    } else {
        let digits = rest.bytes().take(10).take_while(u8::is_ascii_digit).count();
        (Some(rest[..digits].parse().ok()?), rest[digits..].strip_prefix(". ")?)
    };
    let content = content.trim();
    (!content.is_empty()).then_some((depth, number, content))
}

fn push_item(mut item: Item, out: &mut Vec<Block>) {
    if let Some(Block::List(items)) = out.last_mut() {
        item.depth = item.depth.min(items.last().map_or(0, |last| last.depth + 1));
        // Only the first number counts, as everywhere in markdown.
        if item.number.is_some() {
            let sibling = items.iter().rev().take_while(|i| i.depth >= item.depth).find(|i| i.depth == item.depth);
            if let Some(Some(n)) = sibling.map(|s| s.number) {
                item.number = Some(n + 1);
            }
        }
        items.push(item);
    } else {
        item.depth = 0;
        out.push(Block::List(vec![item]));
    }
}

// ---- Inline -----------------------------------------------------------------

/// A pair of these around some text styles it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mark {
    /// `*` or `_`.
    Em(u8),
    Strong,
    Underline,
    Strike,
    Spoiler,
}

impl Mark {
    const fn source(self) -> &'static str {
        match self {
            Self::Em(b'*') => "*",
            Self::Em(_) => "_",
            Self::Strong => "**",
            Self::Underline => "__",
            Self::Strike => "~~",
            Self::Spoiler => "||",
        }
    }

    const fn style(self) -> Style {
        match self {
            Self::Em(_) => Style::ITALIC,
            Self::Strong => Style::BOLD,
            Self::Underline => Style::UNDERLINE,
            Self::Strike => Style::STRIKE,
            Self::Spoiler => Style::empty(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Side {
    /// No counterpart: ordinary characters.
    Text,
    Open,
    Close,
}

enum Token<'a> {
    Text(&'a str),
    Mark(Mark, Side),
    /// Text with a meaning of its own, inside which nothing is parsed.
    Atom(&'a str, Kind),
    /// The text of a masked link, already parsed.
    Link(Inline, &'a str),
}

struct Parser<'a> {
    source: &'a str,
    pos: usize,
    /// Start of the ordinary text not yet turned into a token.
    text: usize,
    tokens: Vec<Token<'a>>,
    /// Indexes in `tokens` of opened marks. A mark is never opened twice, so
    /// this holds at most one of each and searching it takes constant time.
    open: Vec<usize>,
    /// Matching `]` of each `[`, found in a single pass.
    brackets: HashMap<usize, usize>,
    /// Lengths of backtick runs known to have no closing run ahead.
    unclosed: Vec<usize>,
    /// Position of the first `://` at or after `pos`, once looked for.
    next_scheme: Option<usize>,
    /// Mentions and links; not inside the text of a masked link.
    links: bool,
}

impl<'a> Parser<'a> {
    fn new(source: &'a str, links: bool) -> Self {
        Self {
            source,
            pos: 0,
            text: 0,
            tokens: Vec::new(),
            open: Vec::new(),
            brackets: if links { matching_brackets(source) } else { HashMap::new() },
            unclosed: Vec::new(),
            next_scheme: None,
            links,
        }
    }

    fn run(mut self) -> Inline {
        let bytes = self.source.as_bytes();
        while let Some(&byte) = bytes.get(self.pos) {
            let handled = match byte {
                b'\\' => self.escape(),
                b'*' | b'_' | b'~' | b'|' => self.marks(byte),
                b'`' => self.code(),
                b'<' => self.angle(),
                b':' => self.shortcode(),
                b'[' if self.links => self.masked_link(),
                b'h' if self.links => self.autolink(),
                b'@' if self.links => self.everyone(),
                _ if !byte.is_ascii() || matches!(byte, b'0'..=b'9' | b'#') => self.unicode(),
                _ => false,
            };
            if !handled {
                self.pos += self.source[self.pos..].chars().next().map_or(1, char::len_utf8);
            }
        }
        self.flush(self.source.len());
        build(self.tokens)
    }

    fn rest(&self) -> &'a str {
        &self.source[self.pos..]
    }

    /// Ends the pending ordinary text at `end`.
    fn flush(&mut self, end: usize) {
        if self.text < end {
            self.tokens.push(Token::Text(&self.source[self.text..end]));
        }
        self.text = end;
    }

    /// Adds a token that stands for the next `len` bytes.
    fn push(&mut self, len: usize, token: Token<'a>) -> bool {
        self.flush(self.pos);
        self.tokens.push(token);
        self.pos += len;
        self.text = self.pos;
        true
    }

    fn escape(&mut self) -> bool {
        let escaped = self.rest()[1..].chars().next().is_some_and(|c| c.is_ascii_punctuation());
        if escaped {
            self.flush(self.pos);
            self.text = self.pos + 1;
            self.pos += 2;
        }
        escaped
    }

    /// A run of `*`, `_`, `~` or `|`, made of one or several marks.
    fn marks(&mut self, byte: u8) -> bool {
        let start = self.pos;
        let mut left = self.rest().bytes().take_while(|b| *b == byte).count();
        let after = self.source[start + left..].chars().next();
        let before = self.source[..start].chars().next_back();
        let (single, double) = match byte {
            b'*' => (Some(Mark::Em(byte)), Mark::Strong),
            b'_' => (Some(Mark::Em(byte)), Mark::Underline),
            b'~' => (None, Mark::Strike),
            _ => (None, Mark::Spoiler),
        };
        let word = |c: Option<char>| byte == b'_' && c.is_some_and(char::is_alphanumeric);
        let blank = |c: Option<char>| c.is_none_or(char::is_whitespace);
        while left > 0 {
            let Some(single) = single else {
                if left == 1 {
                    self.pos += 1;
                } else {
                    self.delimiter(double, true, true);
                }
                left = left.saturating_sub(2);
                continue;
            };
            let wide = match (self.position(single), self.position(double)) {
                (Some(s), Some(d)) if s > d => {
                    // `***both** one*`: what opened together may close in either order.
                    if left == 2 && self.open[s] == self.open[d] + 1 {
                        self.tokens.swap(self.open[s], self.open[d]);
                    }
                    left == 2
                }
                (Some(_), None) => left == 2,
                _ => left >= 2,
            };
            if wide {
                self.delimiter(double, true, true);
                left -= 2;
            } else {
                let opens = !word(before) && (left > 1 || !blank(after));
                self.delimiter(single, !blank(before) && !word(after), opens);
                left -= 1;
            }
        }
        true
    }

    fn position(&self, mark: Mark) -> Option<usize> {
        self.open.iter().position(|i| matches!(self.tokens[*i], Token::Mark(m, _) if m == mark))
    }

    /// Closes the mark if it was opened, or else opens it, or else leaves it as text.
    fn delimiter(&mut self, mark: Mark, closes: bool, opens: bool) {
        let len = mark.source().len();
        match self.position(mark) {
            // Marks around nothing are text.
            Some(at) if closes && (self.open[at] + 1 < self.tokens.len() || self.text < self.pos) => {
                self.tokens[self.open[at]] = Token::Mark(mark, Side::Open);
                // What opened since then has no counterpart.
                self.open.truncate(at);
                self.push(len, Token::Mark(mark, Side::Close));
            }
            None if opens => {
                self.push(len, Token::Mark(mark, Side::Text));
                self.open.push(self.tokens.len() - 1);
            }
            _ => self.pos += len,
        }
    }

    fn code(&mut self) -> bool {
        let rest = self.rest();
        let fence = rest.bytes().take_while(|b| *b == b'`').count();
        if !self.unclosed.contains(&fence) {
            let mut at = fence;
            while let Some(i) = rest[at..].find('`') {
                let run = rest[at + i..].bytes().take_while(|b| *b == b'`').count();
                if run == fence {
                    let body = &rest[fence..at + i];
                    let trimmed = body.strip_prefix(' ').and_then(|b| b.strip_suffix(' '));
                    let body = trimmed.filter(|b| !b.trim().is_empty()).unwrap_or(body);
                    return self.push(at + i + fence, Token::Atom(body, Kind::Code));
                }
                at += i + run;
            }
            self.unclosed.push(fence);
        }
        self.pos += fence;
        true
    }

    /// Everything written between angle brackets.
    fn angle(&mut self) -> bool {
        let rest = self.rest();
        let Some(end) = rest[1..].find(['>', '<', '\n']).map(|i| i + 1).filter(|i| rest[*i..].starts_with('>')) else {
            return false;
        };
        let inner = &rest[1..end];
        let Some((text, kind)) = custom_emoji(inner).or_else(|| self.links.then(|| reference(inner))?) else {
            return false;
        };
        self.push(end + 1, Token::Atom(if text.is_empty() { &rest[..=end] } else { text }, kind))
    }

    fn shortcode(&mut self) -> bool {
        let rest = &self.rest()[1..];
        let len = rest.bytes().take_while(|b| b.is_ascii_alphanumeric() || b"_+-".contains(b)).count();
        let found = rest[len..].starts_with(':').then(|| emoji::by_shortcode(&rest[..len])).flatten();
        found.is_some_and(|e| self.push(len + 2, Token::Atom(e.glyph(), Kind::Unicode)))
    }

    fn unicode(&mut self) -> bool {
        // The longest emoji sequences are well under this; longer ones are abuse.
        const LONGEST: usize = 64;
        let rest = self.rest();
        let mut chars = rest.chars();
        let candidate = match chars.next() {
            Some(c) if c.is_ascii() => matches!(chars.next(), Some('\u{FE0F}' | '\u{20E3}')),
            Some(c) => matches!(c, '\u{203C}'..='\u{3299}' | '\u{1F000}'..),
            None => false,
        };
        candidate
            && rest[..rest.floor_char_boundary(LONGEST)]
                .graphemes(true)
                .next()
                .filter(|g| emoji::by_glyph(g).is_some())
                .is_some_and(|g| self.push(g.len(), Token::Atom(g, Kind::Unicode)))
    }

    fn everyone(&mut self) -> bool {
        let rest = self.rest();
        let found = ["@everyone", "@here"].into_iter().find(|m| rest.starts_with(m));
        found.is_some_and(|m| self.push(m.len(), Token::Atom(&rest[..m.len()], Kind::Everyone)))
    }

    fn autolink(&mut self) -> bool {
        let rest = self.rest();
        if self.source[..self.pos].ends_with(char::is_alphanumeric) || !has_web_scheme(rest) {
            return false;
        }
        // The address does not swallow the end of the link, bold or spoiler it is in.
        let mut ends = vec!["]("];
        let mut emphasis = Vec::new();
        for index in &self.open {
            match self.tokens[*index] {
                Token::Mark(Mark::Em(byte), _) => emphasis.push(char::from(byte)),
                Token::Mark(mark, _) => ends.push(mark.source()),
                _ => {}
            }
        }
        let end = rest.char_indices().find(|(i, c)| {
            c.is_whitespace()
                || matches!(c, '<' | '>')
                || matches!(c, ']' | '*' | '_' | '~' | '|') && ends.iter().any(|end| rest[*i..].starts_with(end))
        });
        let url = &rest[..end.map_or(rest.len(), |(i, _)| i)];
        let mut url = url.trim_end_matches(emphasis.as_slice());
        let mut extra = url.matches(')').count().saturating_sub(url.matches('(').count());
        while let Some(last) = url.chars().next_back() {
            match last {
                '.' | ',' | ':' | ';' | '!' | '?' | '"' | '\'' | ']' => {}
                ')' if extra > 0 => extra -= 1,
                _ => break,
            }
            url = &url[..url.len() - 1];
        }
        is_web_url(url)
            && self.push(url.len(), Token::Atom(url, Kind::Link { url: url.to_owned().into(), masked: false }))
    }

    /// Whether there is an address between here and `end`. Remembers what it
    /// finds, so that nested brackets do not read the same text again.
    fn scheme_before(&mut self, end: usize) -> bool {
        let at = match self.next_scheme.filter(|at| *at >= self.pos) {
            Some(at) => at,
            None => self.rest().find("://").map_or(usize::MAX, |i| self.pos + i),
        };
        self.next_scheme = Some(at);
        at < end
    }

    /// `[text](address)`.
    fn masked_link(&mut self) -> bool {
        let Some(&close) = self.brackets.get(&self.pos) else { return false };
        let text = &self.source[self.pos + 1..close];
        let Some((url, len)) = self.source[close + 1..].strip_prefix('(').and_then(link_target) else {
            return false;
        };
        if text.trim().is_empty() || !is_web_url(url) {
            return false;
        }
        // A text that looks like another address is shown as it was written.
        if self.scheme_before(close) && text.trim() != url {
            return false;
        }
        let inline = Parser::new(text, false).run();
        let len = close + 2 + len - self.pos;
        self.push(len, Token::Link(inline, url))
    }
}

/// The address right after `(`, and the length up to and including `)`.
fn link_target(rest: &str) -> Option<(&str, usize)> {
    if let Some(inner) = rest.strip_prefix('<') {
        let end = inner.find(['>', '<', '\n'])?;
        return inner[end..].starts_with(">)").then_some((&inner[..end], end + 3));
    }
    let mut depth = 0;
    let end = rest.find(|c: char| {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => return true,
            ')' => depth -= 1,
            _ => {}
        }
        // Brackets are percent-encoded in addresses; stopping there also keeps this linear.
        c.is_whitespace() || matches!(c, '[' | '<')
    })?;
    let url = &rest[..end];
    if rest[end..].starts_with(')') {
        return Some((url, end + 1));
    }
    // An optional title, which nothing shows.
    let title = rest[end..].strip_prefix(" \"")?;
    let close = title.find(['"', '[', '\n'])?;
    title[close..].starts_with("\")").then_some((url, end + 2 + close + 2))
}

fn has_web_scheme(text: &str) -> bool {
    ["https://", "http://"].iter().any(|s| text.get(..s.len()).is_some_and(|t| t.eq_ignore_ascii_case(s)))
}

/// Whether this is a plausible http or https address, the only ones ever opened.
pub(crate) fn is_web_url(url: &str) -> bool {
    has_web_scheme(url)
        && url.split_once("://").is_some_and(|(_, rest)| rest.starts_with(|c: char| c.is_alphanumeric() || c == '['))
        && !url.contains(|c: char| c.is_whitespace() || c.is_control())
}

/// `:name:id` or `a:name:id`.
fn custom_emoji(inner: &str) -> Option<(&str, Kind)> {
    let animated = inner.starts_with("a:");
    let named = &inner[usize::from(animated)..];
    let (name, id) = named.strip_prefix(':')?.split_once(':')?;
    let valid = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'~' | b'-'));
    let id = snowflake(id).filter(|_| valid)?;
    Some((&named[..name.len() + 2], Kind::Emoji { id, animated }))
}

/// Mentions, timestamps, commands and addresses. An empty text means "as written".
fn reference(inner: &str) -> Option<(&str, Kind)> {
    if is_web_url(inner) {
        return Some((inner, Kind::Link { url: inner.to_owned().into(), masked: false }));
    }
    let kind = if let Some(id) = inner.strip_prefix("@&") {
        Kind::Role(snowflake(id)?)
    } else if let Some(id) = inner.strip_prefix('@') {
        Kind::User(snowflake(id.strip_prefix('!').unwrap_or(id))?)
    } else if let Some(id) = inner.strip_prefix('#') {
        Kind::Channel(snowflake(id)?)
    } else if let Some(time) = inner.strip_prefix("t:") {
        let (seconds, style) = match time.split_once(':') {
            Some((seconds, style)) => (seconds, time_style(style)?),
            None => (time, TimeStyle::default()),
        };
        Kind::Timestamp(seconds.parse().ok()?, style)
    } else if inner.starts_with('/') {
        let (name, id) = inner.rsplit_once(':')?;
        return (name.len() > 1).then_some((name, Kind::Command(snowflake(id)?)));
    } else {
        return None;
    };
    Some(("", kind))
}

fn snowflake(id: &str) -> Option<u64> {
    id.bytes().all(|b| b.is_ascii_digit()).then(|| id.parse().ok()).flatten()
}

fn time_style(style: &str) -> Option<TimeStyle> {
    Some(match style {
        "t" => TimeStyle::ShortTime,
        "T" => TimeStyle::LongTime,
        "d" => TimeStyle::ShortDate,
        "D" => TimeStyle::LongDate,
        "f" => TimeStyle::ShortDateTime,
        "F" => TimeStyle::LongDateTime,
        "R" => TimeStyle::Relative,
        _ => return None,
    })
}

fn matching_brackets(source: &str) -> HashMap<usize, usize> {
    let (mut stack, mut found) = (Vec::new(), HashMap::new());
    let mut bytes = source.bytes().enumerate();
    while let Some((i, byte)) = bytes.next() {
        match byte {
            b'\\' => {
                bytes.next();
            }
            b'[' => stack.push(i),
            b']' => {
                // Only those followed by an address matter.
                if let Some(open) = stack.pop()
                    && source[i + 1..].starts_with('(')
                {
                    found.insert(open, i);
                }
            }
            _ => {}
        }
    }
    found
}

/// Turns tokens into text and runs.
fn build(tokens: Vec<Token>) -> Inline {
    let mut text = String::new();
    let mut runs: Vec<Run> = Vec::new();
    let mut add = |part: &str, style: Style, spoiler: u16, kind: Kind| {
        if part.is_empty() {
            return;
        }
        text.push_str(part);
        let run = Run { end: text.len() as u32, style, spoiler, kind };
        match runs.last_mut() {
            Some(last)
                if run.kind == Kind::Text
                    && last.kind == Kind::Text
                    && (last.style, last.spoiler) == (style, spoiler) =>
            {
                last.end = run.end;
            }
            _ => runs.push(run),
        }
    };
    let (mut style, mut spoiler, mut spoilers) = (Style::empty(), 0, 0u16);
    // Pairs are always nested, so each end restores what its start changed.
    let mut outer = Vec::new();
    for token in tokens {
        match token {
            Token::Text(part) => add(part, style, spoiler, Kind::Text),
            Token::Atom(part, kind) => add(part, style, spoiler, kind),
            Token::Mark(mark, Side::Text) => add(mark.source(), style, spoiler, Kind::Text),
            Token::Mark(mark, Side::Open) => {
                outer.push((style, spoiler));
                style |= mark.style();
                if mark == Mark::Spoiler && spoiler == 0 {
                    spoilers = spoilers.saturating_add(1);
                    spoiler = spoilers;
                }
            }
            Token::Mark(_, Side::Close) => (style, spoiler) = outer.pop().unwrap_or_default(),
            Token::Link(inline, url) => {
                let url = gpui_kit::SharedString::from(url.to_owned());
                for (range, run) in inline.iter() {
                    let kind = match &run.kind {
                        Kind::Text | Kind::Code => {
                            Kind::Link { masked: inline.text.as_ref() != url.as_ref(), url: url.clone() }
                        }
                        kind => kind.clone(),
                    };
                    add(&inline.text[range], style | run.style, spoiler.max(run.spoiler), kind);
                }
            }
        }
    }
    Inline { text: text.into(), runs: runs.into() }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
