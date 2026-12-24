//! Messages are Markdown. Where they can't be drawn as such (a notification, the last message of a
//! chat in the sidebar), this gives the words without the symbols. `plainText` in the app
//! (lib/format.ts) does the same.

use regex::Regex;
use std::sync::LazyLock;

fn re(s: &str) -> Regex {
    Regex::new(s).expect("a valid pattern")
}

static FENCE: LazyLock<Regex> = LazyLock::new(|| re(r"^\s*(```|~~~)"));
static RULE: LazyLock<Regex> =
    LazyLock::new(|| re(r"^\s*(?:(?:-\s*){3,}|(?:\*\s*){3,}|(?:_\s*){3,}|={3,})$"));
static TABLE_RULE: LazyLock<Regex> =
    LazyLock::new(|| re(r"^\s*\|?\s*:?-+:?\s*(?:\|\s*:?-+:?\s*)*\|?\s*$"));
static LEAD: LazyLock<Regex> = LazyLock::new(|| {
    re(r"^\s*(?:>\s?)*\s*(?:#{1,6}\s+|[-*+]\s+(?:\[[ xX~]\]\s+)?|(\d+[.)])\s+\[[ xX~]\]\s+)?")
});
static CODE: LazyLock<Regex> = LazyLock::new(|| re(r"``\s?(.+?)\s?``|`([^`\n]+)`"));
static ESCAPED: LazyLock<Regex> = LazyLock::new(|| re(r"\\([\\`*_{}\[\]()#+\-.!|~<>])"));
static LINK: LazyLock<Regex> =
    LazyLock::new(|| re(r"!?\[([^\[\]]*)\]\((?:[^()\s]|\([^()]*\))*(?:\s+[^)]*)?\)"));
static AUTOLINK: LazyLock<Regex> = LazyLock::new(|| re(r"<((?:https?|mailto):[^>\s]+)>"));
static TAG: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)</?(?:br|b|i|u|em|strong|p|sub|sup|kbd|details|summary)\s*/?>"));
static STRONG: LazyLock<Regex> = LazyLock::new(|| re(r"\*\*([^\s*](?:.*?[^\s])?)\*\*"));
static STRONG_LOW: LazyLock<Regex> =
    LazyLock::new(|| re(r"(^|[^\w])__([^\s_](?:.*?[^\s])?)__($|[^\w])"));
static STRIKE: LazyLock<Regex> = LazyLock::new(|| re(r"~~([^\s~](?:.*?[^\s])?)~~"));
static EM: LazyLock<Regex> =
    LazyLock::new(|| re(r"(^|[^\w*])\*([^\s*](?:[^*\n]*[^\s*])?)\*($|[^\w*])"));
static EM_LOW: LazyLock<Regex> =
    LazyLock::new(|| re(r"(^|[^\w])_([^\s_](?:[^\n]*?[^\s_])?)_($|[^\w])"));

/// The text of a message without Markdown or reasoning, on one line.
pub fn plain_text(markdown: &str) -> String {
    let text = crate::providers::strip_think(markdown);
    let mut words: Vec<String> = vec![];
    let mut fenced = false;
    for line in text.lines() {
        if FENCE.is_match(line) {
            fenced = !fenced;
            continue;
        }
        let line = if fenced {
            line.to_string()
        } else if RULE.is_match(line) || (line.contains('|') && TABLE_RULE.is_match(line)) {
            continue;
        } else {
            inline(&LEAD.replace(line, "$1 "))
        };
        words.extend(line.split_whitespace().map(String::from));
    }
    words.join(" ")
}

fn inline(line: &str) -> String {
    // What is inside backticks is not Markdown: it goes back as it was at the end.
    let mut code: Vec<String> = vec![];
    let mut hold = |s: &str| {
        code.push(s.to_string());
        "\u{E000}".to_string()
    };
    let mut s = CODE
        .replace_all(line, |c: &regex::Captures| {
            hold(c.get(1).or(c.get(2)).map_or("", |m| m.as_str()))
        })
        .into_owned();
    if code.is_empty() {
        s = ESCAPED.replace_all(&s, "$1").into_owned();
    }
    let trimmed = s.trim();
    if trimmed.len() > 1 && trimmed.starts_with('|') && trimmed.ends_with('|') {
        s = trimmed
            .trim_matches('|')
            .split('|')
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
    }
    for (find, put) in [
        (&LINK, "$1"),
        (&AUTOLINK, "$1"),
        (&TAG, " "),
        (&STRONG, "$1"),
        (&STRONG_LOW, "$1$2$3"),
        (&STRIKE, "$1"),
        (&EM, "$1$2$3"),
        (&EM_LOW, "$1$2$3"),
    ] {
        // Twice: neighbours share the space between them, so one pass skips every other one.
        for _ in 0..2 {
            s = find.replace_all(&s, put).into_owned();
        }
    }
    let mut code = code.into_iter();
    s.chars()
        .map(|c| match c {
            '\u{E000}' => code.next().unwrap_or_default(),
            c => c.to_string(),
        })
        .collect()
}

/// The same, cut to `max` characters.
pub fn snippet(markdown: &str, max: usize) -> String {
    let flat = plain_text(markdown);
    if flat.chars().count() <= max {
        return flat;
    }
    let cut: String = flat.chars().take(max).collect();
    format!("{}…", cut.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_only_the_words() {
        for (md, plain) in [
            (
                "**Listo**, ya está _todo_ hecho.",
                "Listo, ya está todo hecho.",
            ),
            (
                "## Resumen\n\n- **Uno**: `a_b`\n- [x] Dos\n1. Tres",
                "Resumen Uno: a_b Dos 1. Tres",
            ),
            (
                "Mirá [la guía](https://a.com/x_(y)) y <https://b.com>",
                "Mirá la guía y https://b.com",
            ),
            ("![captura](a.png) ~~no~~ ***sí***", "captura no sí"),
            (
                "| Mes | Total |\n|---|:-:|\n| Enero | 3 |",
                "Mes · Total Enero · 3",
            ),
            (
                "> una cita\n\n---\n\n```rust\nlet a = *b;\n```",
                "una cita let a = *b;",
            ),
            ("<think>mmm **a**</think>\n\n**Hola**", "Hola"),
            ("**usa `x*y*z` ya**", "usa x*y*z ya"),
            // Not Markdown.
            (
                "2 * 3 * 4, snake_case_name y *.txt",
                "2 * 3 * 4, snake_case_name y *.txt",
            ),
            ("*uno* *dos* _tres_ _cuatro_", "uno dos tres cuatro"),
            ("a | b y 3 - 2", "a | b y 3 - 2"),
        ] {
            assert_eq!(plain_text(md), plain, "{md}");
        }
        assert_eq!(snippet("**abcdef** ghi", 7), "abcdef…");
    }
}
