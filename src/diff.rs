//! The difference between two texts, line by line.

/// Lines around a change that are shown too.
const AROUND: usize = 3;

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

/// What to show: the changes with some lines around them. Each part starts with
/// its line number in the new text.
pub fn lines(old: &str, new: &str) -> Vec<String> {
    let [a, b] = [old, new].map(|text| text.split_inclusive('\n').collect::<Vec<_>>());
    let mut out = Vec::new();
    let all = compare(&a, &b).unwrap_or_else(|| {
        out.push("too many changes to compare, this is all of both".into());
        let old = a.iter().map(|line| ('-', *line));
        old.chain(b.iter().map(|line| ('+', *line))).collect()
    });
    let mut near = vec![false; all.len()];
    for (at, _) in all.iter().enumerate().filter(|(_, (sign, _))| *sign != ' ') {
        let end = (at + AROUND + 1).min(all.len());
        near[at.saturating_sub(AROUND)..end].fill(true);
    }
    let mut number = 1;
    for (at, (sign, line)) in all.iter().enumerate() {
        if near[at] {
            if at == 0 || !near[at - 1] {
                out.push(format!("line {number}"));
            }
            let text = line.strip_suffix('\n');
            out.push(format!("{sign}{}", text.unwrap_or(line)));
            if text.is_none() {
                out.push("\\ no line break at the end".into());
            }
        }
        number += usize::from(*sign != '-');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_changes_with_the_lines_around() {
        let old = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n";
        let new = "0\n1\n2\n3\n4\n5\n6\n7\n8\n9\n11\n12\n";
        let expected = [
            "line 1", "+0", " 1", " 2", " 3", "line 8", " 7", " 8", " 9", "-10", " 11", " 12",
        ];
        assert_eq!(lines(old, new), expected);
        assert_eq!(lines(old, old), [""; 0]);
        assert_eq!(lines("", "a\n"), ["line 1", "+a"]);
        let expected = ["line 1", "-a", "+a", "\\ no line break at the end"];
        assert_eq!(lines("a\n", "a"), expected);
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
        let expected = [
            "line 1",
            "-0",
            "+first",
            " 1",
            " 2",
            " 3",
            "line 49997",
            " 49996",
            " 49997",
            " 49998",
            "-49999",
            "+last",
        ];
        assert_eq!(lines(&old, &new), expected);
    }

    #[test]
    fn very_long_texts_are_fast() {
        let text =
            |word: &str| -> String { (0..100_000).map(|n| format!("{word}{n}\n")).collect() };
        let (old, new) = (text("a"), text("b"));
        let start = std::time::Instant::now();
        assert_eq!(lines(&old, &new).len(), 200_002);
        assert!(start.elapsed().as_secs() < 5);
    }
}
