//! What the user wrote in a sign-in card, kept in memory to take it out of everything the agent
//! gets from the pages afterwards: their text, addresses, titles, errors and pictures.

use base64::Engine;

const MASK: &str = "•••";
/// Shorter than this it would match by chance (and its field is never read anyway).
const MIN: usize = 3;
/// Shorter than this it only counts as a whole word.
const LOOSE: usize = 6;
/// A page's elements are listed with at most this much of their text.
const LISTED: usize = 80;

/// The private values of one agent's browser.
#[derive(Default, Clone)]
pub struct Private {
    /// Lowercase, longest first, in each way a page may write them.
    forms: Vec<Vec<char>>,
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

impl Private {
    pub fn is_empty(&self) -> bool {
        self.forms.is_empty()
    }

    pub fn add(&mut self, values: &[String]) {
        let b64 = base64::engine::general_purpose::STANDARD_NO_PAD;
        let b64_url = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        for v in values {
            let v = v.trim();
            if v.chars().count() < MIN {
                continue;
            }
            let form: String = url::form_urlencoded::byte_serialize(v.as_bytes()).collect();
            let squashed = v.split_whitespace().collect::<Vec<_>>().join(" ");
            let mut ways = vec![
                v.to_string(),
                squashed,
                form.replace('+', "%20"),
                // Addresses often leave the @ as it is.
                form.replace("%40", "@"),
                form,
            ];
            if v.chars().count() >= LOOSE {
                ways.push(b64.encode(v));
                ways.push(b64_url.encode(v));
            }
            for w in ways {
                let w: Vec<char> = w.chars().map(lower).collect();
                if !self.forms.contains(&w) {
                    self.forms.push(w);
                }
            }
        }
        self.forms.sort_by_key(|f| std::cmp::Reverse(f.len()));
    }

    /// The text without any of the values.
    pub fn hide(&self, text: &str) -> String {
        if self.forms.is_empty() || text.is_empty() {
            return text.to_string();
        }
        let chars: Vec<char> = text.chars().collect();
        let low: Vec<char> = chars.iter().copied().map(lower).collect();
        let mut out = String::with_capacity(text.len());
        let mut i = 0;
        while i < chars.len() {
            match self.forms.iter().find(|f| found_at(&low, i, f)) {
                Some(f) => {
                    out.push_str(MASK);
                    i += f.len();
                }
                None => {
                    out.push(chars[i]);
                    i += 1;
                }
            }
        }
        out
    }

    pub fn shows(&self, text: &str) -> bool {
        !self.forms.is_empty() && {
            let low: Vec<char> = text.chars().map(lower).collect();
            (0..low.len()).any(|i| self.forms.iter().any(|f| found_at(&low, i, f)))
        }
    }

    /// The same for a line of the list of elements, where a long text was cut and may end with only
    /// the start of a value.
    pub fn hide_listed(&self, line: &str) -> String {
        let line = self.hide(line);
        if self.forms.is_empty() || line.chars().count() < LISTED {
            return line;
        }
        let chars: Vec<char> = line.chars().collect();
        let low: Vec<char> = chars.iter().copied().map(lower).collect();
        for f in &self.forms {
            for n in (MIN + 1..f.len()).rev() {
                let start = (0..low.len().saturating_sub(n - 1)).find(|&i| {
                    low[i..].starts_with(&f[..n])
                        && low.get(i + n).is_none_or(|c| matches!(c, '"' | ' '))
                        && (i == 0 || !low[i - 1].is_alphanumeric())
                });
                if let Some(i) = start {
                    let head: String = chars[..i].iter().collect();
                    let tail: String = chars[i + n..].iter().collect();
                    return format!("{head}{MASK}{tail}");
                }
            }
        }
        line
    }
}

fn found_at(low: &[char], i: usize, f: &[char]) -> bool {
    if !low[i..].starts_with(f) {
        return false;
    }
    f.len() >= LOOSE
        || (!(i > 0 && low[i - 1].is_alphanumeric())
            && !low.get(i + f.len()).is_some_and(|c| c.is_alphanumeric()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(values: &[&str]) -> Private {
        let mut p = Private::default();
        p.add(&values.iter().map(|v| v.to_string()).collect::<Vec<_>>());
        p
    }

    #[test]
    fn values_are_taken_out_however_the_page_writes_them() {
        let p = with(&["Ana@Mail.com", "S3creta! x", "ana"]);
        for (text, clean) in [
            ("Hi ana@mail.com, bye", "Hi •••, bye"),
            (
                "https://a.com/?u=Ana%40Mail.com&p=S3creta%21+x",
                "https://a.com/?u=•••&p=•••",
            ),
            ("p=S3creta%21%20x", "p=•••"),
            ("hint=QW5hQE1haWwuY29t", "hint=•••"),
            // A short one only as a word: it is part of too many others.
            ("Ana's banana, analysis", "•••'s banana, analysis"),
        ] {
            assert_eq!(p.hide(text), clean);
            assert!(p.shows(text));
        }
        assert!(!p.shows("nothing here"));
        assert_eq!(Private::default().hide("ana@mail.com"), "ana@mail.com");
        assert_eq!(with(&["", " 5 "]).hide("5 of 5"), "5 of 5");
    }

    #[test]
    fn a_value_cut_in_a_list_does_not_show_its_start() {
        let p = with(&["ana.garcia@mail.com"]);
        let line = format!("[3] button \"{} ana.garc\" (open)", "x".repeat(70));
        let out = p.hide_listed(&line);
        assert!(
            !out.contains("ana.g") && out.ends_with("•••\" (open)"),
            "{out}"
        );
        assert_eq!(p.hide_listed("[1] a \"ana.garc\""), "[1] a \"ana.garc\"");
    }
}
