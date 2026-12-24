//! Logs and command output go to a page: passwords, tokens and people's email addresses are covered first.

use regex::Regex;
use std::sync::LazyLock;

static RULES: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
    [
        (r"://[^/@\s]+@", "://***@"),
        (
            r#"(?i)("?[a-z_-]*(?:password|passwd|secret|token|api_?key|authorization|cookie|private_?key)"?\s*[=:]\s*)("[^"]*"|(?:bearer\s+)?[^\s,;&}]+)"#,
            "${1}***",
        ),
        (r"(?i)\bbearer\s+[a-z0-9._~+/=-]{8,}", "Bearer ***"),
        (r"\beyJ[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+", "***"),
        (r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}", "<email>"),
        // Colours of a terminal.
        (r"\x1b\[[0-9;?]*[A-Za-z]", ""),
    ]
    .into_iter()
    .filter_map(|(pattern, to)| Some((Regex::new(pattern).ok()?, to)))
    .collect()
});

pub fn clean(text: &str) -> String {
    RULES.iter().fold(text.to_owned(), |t, (rule, to)| {
        rule.replace_all(&t, *to).into_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_and_addresses_are_covered() {
        assert_eq!(RULES.len(), 6);
        for (from, to) in [
            (
                "mongodb://crm:hunter2@mongo:27017/x",
                "mongodb://***@mongo:27017/x",
            ),
            (r#"{"password":"a b","n":1}"#, r#"{"password":***,"n":1}"#),
            ("API_KEY=abc next", "API_KEY=*** next"),
            ("Authorization: Bearer abcdefgh1234", "Authorization: ***"),
            ("sent bearer abcdefgh1234 off", "sent Bearer *** off"),
            ("t eyJhbGciOiJI.eyJzdWIi.c2ln", "t ***"),
            ("mail to olga@acme.com now", "mail to <email> now"),
            ("\u{1b}[31mred\u{1b}[0m", "red"),
            ("nothing here", "nothing here"),
        ] {
            assert_eq!(clean(from), to);
        }
    }
}
