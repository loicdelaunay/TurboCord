use super::*;
use std::time::{Duration, Instant};

/// Compact notation: `[flags:text]` for each styled run.
fn show(inline: &Inline) -> String {
    let mut end = 0;
    inline
        .iter()
        .map(|(range, run)| {
            assert_eq!(range.start, end);
            assert!(range.end > range.start);
            end = range.end;
            let text = &inline.text[range];
            let mut tags = String::new();
            for (flag, tag) in [(Style::BOLD, 'b'), (Style::ITALIC, 'i'), (Style::UNDERLINE, 'u'), (Style::STRIKE, 's')]
            {
                if run.style.contains(flag) {
                    tags.push(tag);
                }
            }
            if run.spoiler > 0 {
                tags.push_str(&format!("|{}", run.spoiler));
            }
            match &run.kind {
                Kind::Text => {}
                Kind::Link { url, masked: false } if url.as_ref() == text => tags.push_str("url"),
                Kind::Link { url, masked: true } => tags.push_str(&format!("→{url}")),
                kind => tags.push_str(&format!("{kind:?}")),
            }
            if tags.is_empty() { text.to_owned() } else { format!("[{tags}:{text}]") }
        })
        .collect()
}

fn inline(source: &str) -> String {
    show(&parse_inline(source))
}

#[test]
fn styles() {
    for (source, expected) in [
        ("**bold** *it* _it_ __un__ ~~st~~", "[b:bold] [i:it] [i:it] [u:un] [s:st]"),
        ("***both***", "[bi:both]"),
        ("***both** one*", "[bi:both][i: one]"),
        ("***both* one**", "[bi:both][b: one]"),
        ("**a *b* c**", "[b:a ][bi:b][b: c]"),
        ("*a **b** c*", "[i:a ][bi:b][i: c]"),
        ("**a *b** c", "[b:a *b] c"),
        ("__**x**__", "[bu:x]"),
        ("___x___", "[iu:x]"),
        ("~~**__*a*__**~~", "[bius:a]"),
        ("**line\nbreak**", "[b:line\nbreak]"),
        // Not styles.
        ("2 * 3 * 4", "2 * 3 * 4"),
        ("snake_case_name", "snake_case_name"),
        ("**open", "**open"),
        ("****", "****"),
        ("a ** b", "a ** b"),
        ("~~", "~~"),
        ("~one~ |one|", "~one~ |one|"),
        (r"\*no\* \_no\_ \\ \a", r"*no* _no_ \ \a"),
        ("été*là*", "été[i:là]"),
    ] {
        assert_eq!(inline(source), expected, "{source}");
    }
}

#[test]
fn code_wins_over_styles() {
    assert_eq!(inline("`**a**`"), "[Code:**a**]");
    assert_eq!(inline("``a ` b``"), "[Code:a ` b]");
    assert_eq!(inline("`` ` ``"), "[Code:`]");
    assert_eq!(inline("**`a`**"), "[bCode:a]");
    assert_eq!(inline("`open"), "`open");
    assert_eq!(inline(r"\`a`"), "`a`");
}

#[test]
fn spoilers_are_numbered() {
    assert_eq!(inline("||a **b**|| c ||d||"), "[|1:a ][b|1:b] c [|2:d]");
    assert_eq!(inline("||||"), "||||");
}

#[test]
fn links() {
    for (source, expected) in [
        ("see https://a.example/b.", "see [url:https://a.example/b]."),
        ("(https://a.example/x_(y))", "([url:https://a.example/x_(y)])"),
        ("<https://a.example/>", "[url:https://a.example/]"),
        ("||https://a.example||", "[|1url:https://a.example]"),
        ("**https://a.example**", "[burl:https://a.example]"),
        ("[text](https://a.example)", "[→https://a.example:text]"),
        ("[**t** x](<https://a.example/(>)", "[b→https://a.example/(:t][→https://a.example/(: x]"),
        ("[a](https://a.example/ \"title\")", "[→https://a.example/:a]"),
        ("[a [b]](https://a.example/(c))", "[→https://a.example/(c):a [b]]"),
        ("[HTTPS](HTTPS://A.example)", "[→HTTPS://A.example:HTTPS]"),
        // Only the web, and no text posing as another address.
        ("[x](javascript:alert(1))", "[x](javascript:alert(1))"),
        ("[x](file:///etc/passwd)", "[x](file:///etc/passwd)"),
        ("javascript:alert", "javascript:alert"),
        ("[https://good.example](https://bad.example)", "[[url:https://good.example]]([url:https://bad.example])"),
        ("[ ](https://a.example)", "[ ]([url:https://a.example])"),
        ("https://", "https://"),
        ("xhttps://a.example", "xhttps://a.example"),
    ] {
        assert_eq!(inline(source), expected, "{source}");
    }
}

#[test]
fn mentions_and_entities() {
    for (source, expected) in [
        ("<@12> <@!13>", "[User(12):<@12>] [User(13):<@!13>]"),
        ("<@&14><#15>", "[Role(14):<@&14>][Channel(15):<#15>]"),
        ("@everyone @here", "[Everyone:@everyone] [Everyone:@here]"),
        ("</play song:99>", "[Command(99):/play song]"),
        ("<:cat:16>", "[Emoji { id: 16, animated: false }::cat:]"),
        ("<a:cat:16>", "[Emoji { id: 16, animated: true }::cat:]"),
        ("<t:1700000000:R>", "[Timestamp(1700000000, Relative):<t:1700000000:R>]"),
        ("<t:-5>", "[Timestamp(-5, ShortDateTime):<t:-5>]"),
        (":tada: 👍🏽 1️⃣ é", "[Unicode:🎉] [Unicode:👍🏽] [Unicode:1️⃣] é"),
        // Malformed ones are text.
        (
            "<@> <@x> <#> <t:1:Z> <:zz:> <@99999999999999999999999>",
            "<@> <@x> <#> <t:1:Z> <:zz:> <@99999999999999999999999>",
        ),
        ("1 < 2 > 1", "1 < 2 > 1"),
        ("12:30:45 :nope:", "12:30:45 :nope:"),
    ] {
        assert_eq!(inline(source), expected, "{source}");
    }
}

fn outline(source: &str) -> String {
    fn block(b: &Block) -> String {
        match b {
            Block::Paragraph(i) => format!("p({})", show(i)),
            Block::Heading(n, i) => format!("h{n}({})", show(i)),
            Block::Subtext(i) => format!("sub({})", show(i)),
            Block::Quote(b) => format!("q({})", b.iter().map(block).collect::<String>()),
            Block::Code { lang, text } => format!("code[{}]({text})", lang.as_deref().unwrap_or("")),
            Block::List(items) => items
                .iter()
                .map(|i| {
                    let marker = i.number.map_or("-".to_owned(), |n| format!("{n}."));
                    format!("{}{marker}{};", ">".repeat(i.depth.into()), show(&i.content))
                })
                .collect(),
        }
    }
    parse(source).blocks.iter().map(block).collect::<Vec<_>>().join(" ")
}

#[test]
fn blocks_are_split() {
    for (source, expected) in [
        ("a\nb\n\nc", "p(a\nb\n\nc)"),
        ("# T\ntext\n## U\n-# small\n#no", "h1(T) p(text) h2(U) sub(small) p(#no)"),
        ("> a\n> **b**\nc", "q(p(a\n[b:b])) p(c)"),
        ("a\n>>> b\nc\n> d", "p(a) q(p(b\nc\n> d))"),
        ("> # t\n> - i", "q(h1(t)-i;)"),
        ("- a\n  - b\n    more\n- c", "-a;>-b\nmore;-c;"),
        ("3. a\n3. b\n1. c", "3.a;4.b;5.c;"),
        ("      - deep", "-deep;"),
        ("```rs\nlet a = 1;\n```", "code[rs](let a = 1;)"),
        ("```one line```", "code[](one line)"),
        ("see ```x\ny\n``` end", "p(see ) code[x](y) p( end)"),
        ("> ```\n> q\n> ```", "q(code[](q))"),
        ("```open\nno end", "p(```open\nno end)"),
        ("``````", "p(``````)"),
        ("# ", "p(# )"),
        ("", ""),
        ("\n\n", ""),
    ] {
        assert_eq!(outline(source), expected, "{source:?}");
    }
}

#[test]
fn emoji_only_messages_are_jumbo() {
    for source in ["🎉", "🎉 👍🏽\n<:a:1>", ":tada:"] {
        assert!(parse(source).jumbo, "{source}");
    }
    for source in ["🎉 a", "", " ", "# 🎉", "||🎉|| <@1>", &"🎉".repeat(31)] {
        assert!(!parse(source).jumbo, "{source}");
    }
}

/// Pseudo-random documents made of the characters the parser cares about.
#[test]
fn never_panics_on_noise() {
    const PARTS: [&str; 44] = [
        "*",
        "**",
        "_",
        "__",
        "~~",
        "||",
        "`",
        "```",
        "\\",
        "[",
        "]",
        "(",
        ")",
        "](",
        "<",
        ">",
        "> ",
        ">>> ",
        "\n",
        "# ",
        "-# ",
        "- ",
        "  ",
        "1. ",
        "https://a.b",
        "<@1>",
        "<t:1:R>",
        ":tada:",
        ":",
        "@everyone",
        "é",
        "🎉",
        "👨‍👩‍👧",
        "\u{200D}",
        "\u{FE0F}",
        "\u{20E3}",
        "1",
        "a",
        " ",
        "h",
        "<a:x:2>",
        "\u{301}",
        "\r",
        "\0",
    ];
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % n as u64) as usize
    };
    for _ in 0..20_000 {
        let source: String = (0..next(24)).map(|_| PARTS[next(PARTS.len())]).collect();
        // `show` checks that runs cover the text.
        outline(&source);
        inline(&source);
    }
}

#[test]
fn hostile_input_takes_linear_time() {
    const SIZE: usize = 200_000;
    for pattern in [
        "*",
        "_",
        "**a",
        "*a ",
        "~~",
        "||a",
        "`",
        "` `` ",
        "[",
        "[](",
        "[a](http://a",
        "](",
        "<",
        "<@",
        "<http://a",
        "```",
        "```a",
        "``` ",
        ":a",
        "https://",
        "https://a)",
        "https://a.",
        "> ",
        "> a\n",
        ">",
        "\n",
        "- a\n",
        "- a\n  b\n",
        "- a\n  - b\n",
        "  b\n",
        "1. a\n",
        "# a\n",
        "\\",
        "@",
        "👨\u{200D}",
        "🏽",
        "e\u{301}",
        "((",
        "[http://a](http://b)",
        "[x](http://a",
        "**https://a",
        "||https://a_",
        "_https://a",
        "[[http://a](http://b)",
        "***a**b*",
        "__*a_",
    ] {
        let source = pattern.repeat(SIZE / pattern.len());
        let start = Instant::now();
        parse(&source);
        // Quadratic behaviour would take minutes at this size.
        assert!(start.elapsed() < Duration::from_secs(5), "{pattern:?} took {:?}", start.elapsed());
    }
}
