//! moy.toml. Only one table is known, so a small strict reader is enough:
//! anything it does not understand is an error, never a guess.
//!
//! ```toml
//! [skip]
//! macos = ["i3"]
//! linux = ["aerospace"]
//! ```

use crate::text;

pub const DEFAULT: &str = "\
# packages that are not needed on a system
# [skip]
# macos = [\"i3\"]
# linux = [\"aerospace\"]
";

/// The packages to skip on `os` (\"macos\" or \"linux\").
pub fn skipped(text: &str, os: &str) -> Result<Vec<String>, String> {
    let mut found = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut in_skip = false;
    let mut lines = text.lines().enumerate();

    while let Some((number, line)) = lines.next() {
        let fail = |what: &str| format!("moy.toml line {}\n{what}", number + 1);
        let line = without_comment(line).trim().to_string();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            if line != "[skip]" || in_skip {
                return Err(fail(text::ONE_SKIP));
            }
            in_skip = true;
            continue;
        }
        let (key, value) = line.split_once('=').ok_or_else(|| fail(text::A_NAME))?;
        let key = key.trim().to_string();
        if !in_skip {
            return Err(fail(text::BELOW_SKIP));
        }
        if !matches!(key.as_str(), "macos" | "linux") {
            return Err(fail(text::A_SYSTEM));
        }
        if seen.contains(&key) {
            return Err(fail(text::TWICE));
        }

        // An array may continue on the next lines.
        let mut value = value.trim().to_string();
        while !closed(&value) {
            let (_, next) = lines.next().ok_or_else(|| fail(text::NO_END))?;
            value.push(' ');
            value.push_str(without_comment(next).trim());
        }
        let names = list(&value).ok_or_else(|| fail(text::A_LIST))?;
        if key == os {
            found = names;
        }
        seen.push(key);
    }
    Ok(found)
}

fn without_comment(line: &str) -> &str {
    let mut quote = None;
    for (at, c) in line.char_indices() {
        match (quote, c) {
            (None, '#') => return &line[..at],
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if q == c => quote = None,
            _ => {}
        }
    }
    line
}

/// Is there a `]` outside quotes?
fn closed(value: &str) -> bool {
    let mut quote = None;
    for c in value.chars() {
        match (quote, c) {
            (None, ']') => return true,
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if q == c => quote = None,
            _ => {}
        }
    }
    // Not a list at all: let `list` report it.
    !value.starts_with('[')
}

fn list(value: &str) -> Option<Vec<String>> {
    let mut rest = value.strip_prefix('[')?.strip_suffix(']')?.trim();
    let mut names = Vec::new();
    while !rest.is_empty() {
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let end = rest[1..].find(quote)? + 1;
        let name = &rest[1..end];
        if name.contains('\\') {
            return None;
        }
        names.push(name.to_string());
        rest = rest[end + 1..].trim_start();
        if !rest.is_empty() {
            rest = rest.strip_prefix(',')?.trim_start();
        }
    }
    Some(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lists() {
        let text =
            "# hi\n[skip]\nmacos = [\"i3\", 'a#b'] # why\nlinux = [\n  \"x\", # one\n  \"y\",\n]\n";
        assert_eq!(skipped(text, "macos").unwrap(), ["i3", "a#b"]);
        assert_eq!(skipped(text, "linux").unwrap(), ["x", "y"]);
        assert!(skipped(DEFAULT, "linux").unwrap().is_empty());
        assert!(skipped("[skip]\nmacos = []", "macos").unwrap().is_empty());
    }

    #[test]
    fn refuses_what_it_does_not_know() {
        for bad in [
            "[other]",
            "macos = [\"a\"]",
            "[skip]\nwindows = []",
            "[skip]\nmacos = \"a\"",
            "[skip]\nmacos = [a]",
            "[skip]\nmacos = [\"a\" \"b\"]",
            "[skip]\nmacos = [\"a\"",
            "[skip]\nmacos = []\nmacos = []",
            "[skip]\nnonsense",
        ] {
            assert!(skipped(bad, "macos").is_err(), "{bad}");
        }
    }

    #[test]
    fn says_what_is_wrong() {
        for (text, why) in [
            ("macos = []\n[skip]", text::BELOW_SKIP),
            ("[skip]\n[skip]", text::ONE_SKIP),
            ("[skip]\nmac = []", text::A_SYSTEM),
            ("[skip]\nmacos", text::A_NAME),
            ("[skip]\nmacos = [a]", text::A_LIST),
            ("[skip]\nmacos = []\nmacos = []", text::TWICE),
            ("[skip]\nmacos = [", text::NO_END),
        ] {
            let said = skipped(text, "macos").unwrap_err();
            assert!(said.ends_with(&format!("\n{why}")), "{text}: {said}");
        }
        // The example in the phrase is right.
        let example = text::A_NAME.strip_prefix("like ").unwrap();
        let found = skipped(&format!("[skip]\n{example}"), "macos");
        assert_eq!(found, Ok(vec!["i3".to_string()]));
    }
}
