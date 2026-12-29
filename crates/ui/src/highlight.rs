//! Light syntax highlighting for code blocks.
//!
//! One tokenizer driven by a small description of each language family. It only
//! aims at telling comments, strings, numbers, keywords and names apart: real
//! grammars weigh megabytes for snippets of a few lines.

use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Token {
    Comment,
    String,
    Number,
    Keyword,
    /// A name starting with a capital letter.
    Type,
    /// A name followed by a parenthesis.
    Call,
    /// Added and removed lines of a diff.
    Added,
    Removed,
    /// Markup tags, preprocessor directives, attributes, diff hunks.
    Meta,
}

struct Grammar {
    line_comments: &'static [&'static str],
    block_comment: Option<(&'static str, &'static str)>,
    quotes: &'static [char],
    /// Characters starting a [`Token::Meta`] word.
    meta: &'static [char],
    keywords: &'static str,
}

const SLASHES: Grammar = Grammar {
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    quotes: &['"', '\''],
    meta: &['#', '@'],
    keywords: "",
};
const HASHES: Grammar =
    Grammar { line_comments: &["#"], block_comment: None, quotes: &['"', '\''], meta: &['@', '$'], keywords: "" };

const C_LIKE: &str = "abstract alignas auto base bool boolean break byte case catch char class co_await co_return \
    const constexpr continue decltype default delegate delete do double else enum event explicit extends extern \
    false final finally float for foreach friend goto if implements import in inline instanceof int interface \
    internal is lock long mutable namespace native new noexcept null nullptr object operator out override package \
    params private protected public readonly ref return sealed short signed sizeof static static_cast string struct \
    super switch synchronized template this throw throws transient true try typedef typename uint union unsigned \
    using var virtual void volatile when where while yield async await";

fn grammar(lang: &str) -> Option<Grammar> {
    Some(match lang {
        "rs" | "rust" => Grammar {
            // Lifetimes make single quotes ambiguous.
            quotes: &['"'],
            meta: &['#'],
            keywords: "as async await bool break char const continue crate dyn else enum extern f32 f64 false fn for i8 \
                i16 i32 i64 i128 if impl in isize let loop match mod move mut pub ref return self Self static str \
                struct super trait true type u8 u16 u32 u64 u128 union unsafe use usize where while",
            ..SLASHES
        },
        "js" | "javascript" | "jsx" | "mjs" | "ts" | "typescript" | "tsx" => Grammar {
            quotes: &['"', '\'', '`'],
            keywords: "abstract any as async await boolean break case catch class const continue debugger declare \
                default delete do else enum export extends false finally for from function get if implements import in \
                instanceof interface keyof let new null number of private protected public readonly return set static \
                string super switch this throw true try type typeof undefined unknown var void while yield",
            ..SLASHES
        },
        "c" | "h" | "cpp" | "c++" | "cc" | "hpp" | "java" | "cs" | "csharp" | "c#" | "dart" | "glsl" | "hlsl" => {
            Grammar { keywords: C_LIKE, ..SLASHES }
        }
        "go" | "golang" => Grammar {
            quotes: &['"', '\'', '`'],
            keywords: "any bool break byte case chan const continue default defer else error fallthrough false float32 \
                float64 for func go goto if import int int32 int64 interface iota map nil package range return rune \
                select string struct switch true type uint uint32 uint64 var",
            ..SLASHES
        },
        "kt" | "kotlin" | "swift" | "scala" | "zig" => Grammar {
            keywords: "actor as async await break case catch class companion const continue data default defer deinit do \
                else enum export extension false final finally for fn fun func guard if implicit import in init inline \
                interface internal is lateinit let match nil null object open operator override package private \
                protocol pub public return sealed self static struct super suspend switch this throw throws trait true \
                try type typealias val var when where while with yield",
            ..SLASHES
        },
        "php" => Grammar {
            line_comments: &["//", "#"],
            meta: &['$', '@'],
            keywords: "abstract array as break case catch class clone const continue default do echo else elseif enum \
                extends false final finally fn for foreach function global if implements include instanceof interface \
                match namespace new null private protected public readonly require return static switch throw trait true \
                try use var while yield",
            ..SLASHES
        },
        "css" | "scss" | "less" => Grammar { meta: &['@', '.', '#', '$'], ..SLASHES },
        "json" | "jsonc" | "json5" => Grammar { meta: &[], keywords: "true false null", ..SLASHES },
        "py" | "python" | "gd" | "gdscript" => Grammar {
            meta: &['@'],
            keywords: "and as assert async await break case class continue def del elif else except False finally for \
                from func global if import in is lambda match None nonlocal not or pass raise return self True try var \
                while with yield",
            ..HASHES
        },
        "rb" | "ruby" | "cr" | "ex" | "elixir" => Grammar {
            keywords: "alias and begin break case class def defmodule defp do else elsif end ensure false fn for if in \
                module next nil not or raise redo require rescue retry return self super then true undef unless until \
                use when while yield",
            ..HASHES
        },
        "sh" | "bash" | "zsh" | "shell" | "fish" | "ps1" | "powershell" | "dockerfile" | "docker" | "make"
        | "makefile" => Grammar {
            keywords: "break case continue do done elif else esac eval exec exit export false fi for function if in \
                local return set shift source then trap true until while ADD ARG CMD COPY ENTRYPOINT ENV EXPOSE FROM RUN \
                USER VOLUME WORKDIR",
            ..HASHES
        },
        "yaml" | "yml" | "toml" | "ini" | "conf" | "cfg" | "properties" | "nix" => Grammar {
            line_comments: &["#", ";"],
            meta: &['[', '&'],
            keywords: "true false null yes no on off",
            ..HASHES
        },
        "lua" | "luau" => Grammar {
            line_comments: &["--"],
            block_comment: Some(("--[[", "]]")),
            meta: &[],
            keywords: "and break do else elseif end false for function goto if in local nil not or repeat return then \
                true until while",
            ..HASHES
        },
        "sql" | "sqlite" | "postgres" | "postgresql" | "mysql" => Grammar {
            line_comments: &["--"],
            meta: &[],
            keywords: "add all alter and as asc begin between by case check column commit constraint create cross \
                default delete desc distinct drop else end exists foreign from full group having if in index inner \
                insert into is join key left like limit not null offset on or order outer primary references returning \
                right rollback select set table then transaction union unique update using values view when where with",
            ..SLASHES
        },
        "html" | "xml" | "svg" | "vue" | "svelte" | "md" => Grammar {
            line_comments: &[],
            block_comment: Some(("<!--", "-->")),
            quotes: &['"'],
            meta: &['<'],
            keywords: "",
        },
        _ => return None,
    })
}

/// Coloured ranges, in order and without overlap. Empty for an unknown language.
pub fn highlight(lang: &str, code: &str) -> Vec<(Range<usize>, Token)> {
    if matches!(lang, "diff" | "patch") {
        return diff(code);
    }
    let Some(grammar) = grammar(lang) else { return Vec::new() };
    let ignore_case = lang.contains("sql");
    let keywords: Vec<&str> = grammar.keywords.split(' ').filter(|k| !k.is_empty()).collect();
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(c) = code[pos..].chars().next() {
        let rest = &code[pos..];
        let (len, token) = if let Some((open, close)) = grammar.block_comment.filter(|(open, _)| rest.starts_with(open))
        {
            let len = rest[open.len()..].find(close).map_or(rest.len(), |i| open.len() + i + close.len());
            (len, Some(Token::Comment))
        } else if grammar.line_comments.iter().any(|m| rest.starts_with(m)) {
            (line_len(rest), Some(Token::Comment))
        } else if grammar.quotes.contains(&c) {
            (string_len(rest, c), Some(Token::String))
        } else if grammar.meta.contains(&c) {
            let word = &rest[c.len_utf8()..];
            let len = word.find(|c: char| !is_word(c) && !matches!(c, '/' | '-' | '!' | '[')).unwrap_or(word.len());
            (c.len_utf8() + len, (len > 0).then_some(Token::Meta))
        } else if c.is_ascii_digit() {
            (rest.find(|c: char| !is_word(c) && c != '.').unwrap_or(rest.len()), Some(Token::Number))
        } else if is_word(c) {
            let len = rest.find(|c| !is_word(c)).unwrap_or(rest.len());
            let word = &rest[..len];
            let is_keyword = if ignore_case {
                keywords.iter().any(|k| k.eq_ignore_ascii_case(word))
            } else {
                keywords.contains(&word)
            };
            let token = if is_keyword {
                Some(Token::Keyword)
            } else if rest[len..].starts_with(['(', '!']) && !rest[len..].starts_with("!=") {
                Some(Token::Call)
            } else {
                c.is_uppercase().then_some(Token::Type)
            };
            (len, token)
        } else {
            (c.len_utf8(), None)
        };
        if let Some(token) = token {
            out.push((pos..pos + len, token));
        }
        pos += len;
    }
    out
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn line_len(rest: &str) -> usize {
    rest.find('\n').unwrap_or(rest.len())
}

/// Ends at the closing quote, or at the end of the line except in template strings.
fn string_len(rest: &str, quote: char) -> usize {
    let mut chars = rest.char_indices().skip(1);
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '\n' if quote != '`' => return i,
            c if c == quote => return i + c.len_utf8(),
            _ => {}
        }
    }
    rest.len()
}

fn diff(code: &str) -> Vec<(Range<usize>, Token)> {
    let mut start = 0;
    code.split_inclusive('\n')
        .filter_map(|line| {
            let range = start..start + line.trim_end_matches('\n').len();
            start += line.len();
            let token = match line.as_bytes().first()? {
                b'+' => Token::Added,
                b'-' => Token::Removed,
                b'@' => Token::Meta,
                _ => return None,
            };
            Some((range, token))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens<'a>(lang: &str, code: &'a str) -> Vec<(&'a str, Token)> {
        highlight(lang, code).into_iter().map(|(range, token)| (&code[range], token)).collect()
    }

    #[test]
    fn tells_tokens_apart() {
        use Token::*;
        assert_eq!(
            tokens("rs", "fn f(a: &'a str) -> Foo { \"x\\\"y\" } // 1"),
            [("fn", Keyword), ("f", Call), ("str", Keyword), ("Foo", Type), ("\"x\\\"y\"", String), ("// 1", Comment)]
        );
        assert_eq!(tokens("py", "x = 0x1F # é"), [("0x1F", Number), ("# é", Comment)]);
        assert_eq!(tokens("sql", "SELECT a"), [("SELECT", Keyword)]);
        assert_eq!(tokens("diff", "+é\n-b\n c"), [("+é", Added), ("-b", Removed)]);
        assert_eq!(tokens("brainfuck", "+-"), []);
    }

    #[test]
    fn survives_unfinished_code() {
        for lang in ["rs", "js", "html", "lua", "yaml", "css", "py"] {
            for code in ["\"abc", "/* é", "'", "`a\nb", "<!-- ", "#", "\\", "é\"é\\", "<", "--[[ x"] {
                let mut end = 0;
                for (range, _) in highlight(lang, code) {
                    assert!(range.start >= end && range.end > range.start && code.get(range.clone()).is_some());
                    end = range.end;
                }
            }
        }
    }
}
