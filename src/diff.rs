//! The difference between two texts, line by line.

use crate::text;

/// More changed lines than this are only counted.
pub const SHOWN: usize = 10;

/// A longer line is cut.
const WIDE: usize = 80;

/// More changed lines than this are not compared: it takes too much time and
/// memory, and nobody reads it.
const MOST: usize = 2000;

/// Every line of both texts: `-` only in the old one, `+` only in the new one,
/// a space in both. A line keeps its line break, so a missing one counts.
///
/// None if too much has changed. This is the way of Eugene Myers: the work grows
/// with the number of changes, and the lines in between cost almost nothing.
fn compare<'a>(a: &[&'a str], b: &[&'a str]) -> Option<Vec<(char, &'a str)>> {
    // A place is (x, y): x lines of a and y lines of b are done. All places with
    // the same x - y are on one diagonal. far[d][k] is the largest x on the
    // diagonal 2 * k - d that d changes can reach.
    let mut far: Vec<Vec<usize>> = Vec::new();
    // Where the change number d starts on this diagonal, and whether it adds.
    let step = |before: &[usize], k: usize| {
        let d = before.len();
        match k == 0 || (k < d && before[k - 1] < before[k]) {
            true => (before[k], true),
            false => (before[k - 1], false),
        }
    };
    let y_of = |x: usize, k: usize, d: usize| x + d - 2 * k;
    let found = 'search: loop {
        let d = far.len();
        if d > MOST {
            return None;
        }
        let mut now = Vec::with_capacity(d + 1);
        for k in 0..=d {
            let mut x = match far.last() {
                None => 0,
                Some(before) => {
                    let (x, adds) = step(before, k);
                    x + usize::from(!adds)
                }
            };
            // Outside of the texts nothing is equal, so it goes no further.
            let mut y = (x + d).wrapping_sub(2 * k);
            while x < a.len() && y < b.len() && a[x] == b[y] {
                (x, y) = (x + 1, y + 1);
            }
            now.push(x);
            if x == a.len() && y == b.len() {
                far.push(now);
                break 'search k;
            }
        }
        far.push(now);
    };
    // And the same way back.
    let mut all = Vec::new();
    let (mut k, mut x) = (found, a.len());
    for d in (0..far.len()).rev() {
        let (from, adds) = match d {
            0 => (0, true),
            _ => step(&far[d - 1], k),
        };
        let start = from + usize::from(!adds);
        all.extend(a[start..x].iter().rev().map(|line| (' ', *line)));
        if d > 0 {
            all.push(match adds {
                true => ('+', b[y_of(start, k, d) - 1]),
                false => ('-', a[from]),
            });
            k -= usize::from(!adds);
        }
        x = from;
    }
    all.reverse();
    Some(all)
}

/// One changed line. `parts` is the text before the change in it, the change,
/// and the text after it.
#[derive(Debug, PartialEq)]
pub struct Line {
    /// `-` for the old text, `+` for the new one.
    pub sign: char,
    /// In the text it is from.
    pub number: usize,
    pub parts: [String; 3],
    /// There are lines between this one and the last one that did not change.
    pub gap: bool,
}

/// The first changed lines, and how many there are in all. In one place the old
/// ones come first. None if there are too many to compare.
pub fn lines(old: &str, new: &str) -> Option<(Vec<Line>, usize)> {
    let [a, b] = [old, new].map(|text| text.split_inclusive('\n').collect::<Vec<_>>());
    let all = compare(&a, &b)?;
    let count = all.iter().filter(|(sign, _)| *sign != ' ').count();
    let mut out: Vec<Line> = Vec::new();
    let (mut x, mut y) = (0, 0);
    for place in all.chunk_by(|(one, _), (two, _)| (*one == ' ') == (*two == ' ')) {
        if place[0].0 == ' ' {
            (x, y) = (x + place.len(), y + place.len());
            continue;
        }
        let gone = place.iter().filter(|(sign, _)| *sign == '-').count();
        let (olds, news) = (&a[x..x + gone], &b[y..y + place.len() - gone]);
        let mut gap = !out.is_empty();
        for (sign, from, ours, others) in [('-', x, olds, news), ('+', y, news, olds)] {
            for (i, line) in ours.iter().enumerate().take(SHOWN - out.len()) {
                out.push(Line {
                    sign,
                    number: from + i + 1,
                    parts: parts(line, others.get(i).copied()),
                    gap,
                });
                gap = false;
            }
        }
        if out.len() == SHOWN {
            break;
        }
        (x, y) = (x + olds.len(), y + news.len());
    }
    Some((out, count))
}

/// Split a line around what is not in the other one.
fn parts(line: &str, other: Option<&str>) -> [String; 3] {
    let text =
        |line: &str| -> Vec<char> { line.strip_suffix('\n').unwrap_or(line).chars().collect() };
    let (ours, other) = (text(line), text(other.unwrap_or_default()));
    let same = ours.iter().zip(&other).take_while(|(x, y)| x == y);
    let mut start = same.count();
    let differs = start;
    let rest = ours[start..].iter().rev().zip(other[start..].iter().rev());
    let tail = rest.take_while(|(x, y)| x == y).count();
    let mut end = ours.len() - tail;
    // Hardly anything in common: then the line is new as a whole.
    if (start + ours.len() - end) * 3 < ours.len().max(other.len()) {
        (start, end) = (ours.len(), ours.len());
    } else {
        // `1000` and `50000` differ as a whole, not only in `1` and `50`.
        let is_word = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric() || *c == '_');
        let changes = [&ours[start..end], &other[start..other.len() - tail]];
        let first = changes.iter().any(|change| is_word(change.first()));
        let last = changes.iter().any(|change| is_word(change.last()));
        while first && start > 0 && is_word(ours.get(start - 1)) {
            start -= 1;
        }
        while last && is_word(ours.get(end)) {
            end += 1;
        }
    }
    // Of a long line only what is around the change.
    let first = match ours.len() > WIDE {
        true => differs.saturating_sub(WIDE / 4).min(ours.len() - WIDE),
        false => 0,
    };
    let last = ours.len().min(first + WIDE);
    let (start, end) = (start.clamp(first, last), end.clamp(first, last));
    let part = |from: usize, to: usize| ours[from..to].iter().collect::<String>();
    let mut parts = [part(first, start), part(start, end), part(end, last)];
    if first > 0 {
        parts[0].insert_str(0, "...");
    }
    if last < ours.len() {
        parts[2].push_str("...");
    }
    if !line.ends_with('\n') {
        parts[2] += &format!("   ({})", text::NO_BREAK);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Like it is on the screen, with the change in brackets.
    fn shown(old: &str, new: &str) -> Vec<String> {
        let (lines, _) = lines(old, new).unwrap();
        let line = |l: &Line| {
            let ([a, b, c], gap) = (&l.parts, if l.gap { "... " } else { "" });
            format!("{gap}{}{} {a}[{b}]{c}", l.sign, l.number)
        };
        lines.iter().map(line).collect()
    }

    #[test]
    fn shows_only_the_changed_lines() {
        let old = "h\nsize=10\ns\nls\ng\n\nend=vim\nx\none\ntwo\nz\n";
        let new = "h\nsize=500\ns\nls\ng\nv\n\nend=nvim\nx\nz\n";
        let expected = [
            "-2 size=[10]",
            "+2 size=[500]",
            "... +6 v[]",
            "... -7 end=[vim]",
            "+8 end=[nvim]",
            "... -9 one[]",
            "-10 two[]",
        ];
        assert_eq!(shown(old, new), expected);
        assert_eq!(shown(old, old), [""; 0]);
        assert_eq!(shown("a b\n", "a b c\n"), ["-1 a b[]", "+1 a b[ c]"]);
        assert_eq!(
            shown("a\n", "a"),
            ["-1 a[]", "+1 a[]   (no line break after)"]
        );
        assert_eq!(
            shown("a b\nc d\n", "x\n"),
            ["-1 a b[]", "-2 c d[]", "+1 x[]"]
        );
        assert_eq!(
            shown("тест=да\n", "тест=нет\n"),
            ["-1 тест=[да]", "+1 тест=[нет]"]
        );
    }

    #[test]
    fn shows_ten_lines_and_counts_the_rest() {
        let text = |word: &str| -> String { (0..8).map(|n| format!("{word}{n}\n")).collect() };
        let (some, all) = lines(&text("a"), &text("b")).unwrap();
        assert_eq!((some.len(), all), (10, 16));
        assert_eq!((some[7].sign, some[8].sign, some[9].number), ('-', '+', 2));
    }

    #[test]
    fn the_change_in_a_long_line_is_always_shown() {
        let far = |parts: [String; 3]| parts.concat();
        let (word, path) = ("a".repeat(150), "/some/bin:".repeat(10));
        for (old, new) in [
            (
                format!("{path}$PATH\n"),
                format!("{path}{}$PATH\n", "/other:".repeat(60)),
            ),
            (format!("{word}x{word}\n"), format!("{word}y{word}\n")),
            (format!("{path}\n"), format!("{path}more\n")),
        ] {
            let (ours, news) = (parts(&old, Some(&new)), parts(&new, Some(&old)));
            assert_ne!(far(ours), far(news), "{old}{new}");
        }
        // Any change at any place, in words and between them.
        for length in [79, 80, 81, 200] {
            for at in 0..length {
                for all in ["a", ".", "a."] {
                    let old: String = all.chars().cycle().take(length).collect();
                    let new = format!("{}#{}\n", &old[..at], &old[at + 1..]);
                    let ours = far(parts(&new, Some(&(old + "\n"))));
                    assert!(
                        ours.contains('#') && ours.len() <= WIDE + 6,
                        "{length} {at} {ours}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_long_line_is_cut_around_the_change() {
        let line = |mid: &str| format!("{}{mid}{}\n", ".".repeat(500), "-".repeat(500));
        let (some, _) = lines(&line("old"), &line("new")).unwrap();
        let expected = [
            format!("...{}", ".".repeat(20)),
            "new".into(),
            format!("{}...", "-".repeat(57)),
        ];
        assert_eq!(some[1].parts, expected);
        let (some, _) = lines("", &line("x")).unwrap();
        assert_eq!(some[0].parts.concat(), ".".repeat(80) + "...");
    }

    /// Without `+` it is the old text, without `-` the new one, and no shorter
    /// way was missed.
    #[test]
    fn both_texts_are_in_the_difference() {
        fn common(a: &[&str], b: &[&str]) -> usize {
            match (a, b) {
                ([x, a @ ..], [y, b @ ..]) if x == y => 1 + common(a, b),
                ([_, rest @ ..], [_, more @ ..]) => common(rest, b).max(common(a, more)),
                _ => 0,
            }
        }
        let mut dice = 7u64;
        let mut text = || {
            let mut below = |n| {
                dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                (dice >> 33) as usize % n
            };
            let n = below(8);
            let text: String = (0..n).map(|_| ["a\n", "b\n", "\n"][below(3)]).collect();
            text + ["", "", "a"][below(3)]
        };
        for _ in 0..2000 {
            let (old, new) = (text(), text());
            let a: Vec<&str> = old.split_inclusive('\n').collect();
            let b: Vec<&str> = new.split_inclusive('\n').collect();
            let all = compare(&a, &b).unwrap();
            let without = |no| -> String {
                let rest = all.iter().filter(|(sign, _)| *sign != no);
                rest.map(|(_, line)| *line).collect()
            };
            assert_eq!((without('+'), without('-')), (old.clone(), new.clone()));
            let both = all.iter().filter(|(sign, _)| *sign == ' ').count();
            assert_eq!(both, common(&a, &b), "{old:?} {new:?}");
        }
    }

    #[test]
    fn two_changes_far_apart_are_two_changes() {
        let old: String = (0..50_000).map(|n| format!("{n}\n")).collect();
        let new = old
            .replacen("0\n", "first\n", 1)
            .replace("49999\n", "last\n");
        let (lines, all) = lines(&old, &new).unwrap();
        assert_eq!(all, 4);
        let places: Vec<_> = lines.iter().map(|l| (l.sign, l.number, l.gap)).collect();
        let last = [('-', 50_000, true), ('+', 50_000, false)];
        assert_eq!(places, [[('-', 1, false), ('+', 1, false)], last].concat());
    }

    #[test]
    fn very_long_texts_are_fast() {
        let text =
            |word: &str| -> String { (0..100_000).map(|n| format!("{word}{n}\n")).collect() };
        let (old, new) = (text("a"), text("b"));
        let start = std::time::Instant::now();
        assert_eq!(lines(&old, &new), None);
        assert!(start.elapsed().as_secs() < 5);
    }
}
