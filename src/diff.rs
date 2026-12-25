//! The difference between two texts, line by line.

/// Lines around a change that are shown too.
const AROUND: usize = 3;

/// More work than this is not worth it: 2000 changed lines against 2000.
const MOST: usize = 4_000_000;

/// Every line of both texts: `-` only in the old one, `+` only in the new one,
/// a space in both. A line keeps its line break, so a missing one counts.
fn compare<'a>(old: &'a str, new: &'a str) -> Vec<(char, &'a str)> {
    let mut a: Vec<&str> = old.split_inclusive('\n').collect();
    let mut b: Vec<&str> = new.split_inclusive('\n').collect();
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let (head, mut a) = (a.drain(..start).collect::<Vec<_>>(), a);
    b.drain(..start);
    let end = a.iter().rev().zip(b.iter().rev());
    let end = end.take_while(|(x, y)| x == y).count();
    let tail = a.split_off(a.len() - end);
    b.truncate(b.len() - end);

    let mut all: Vec<(char, &str)> = head.into_iter().map(|line| (' ', line)).collect();
    let (mut i, mut j) = (0, 0);
    // most[i][j]: how many lines a[i..] and b[j..] can have in common.
    let wide = b.len() + 1;
    if a.len().saturating_mul(b.len()) <= MOST {
        let mut most = vec![0u32; (a.len() + 1) * wide];
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                most[i * wide + j] = if a[i] == b[j] {
                    most[(i + 1) * wide + j + 1] + 1
                } else {
                    most[(i + 1) * wide + j].max(most[i * wide + j + 1])
                };
            }
        }
        while i < a.len() && j < b.len() {
            if a[i] == b[j] {
                all.push((' ', a[i]));
                (i, j) = (i + 1, j + 1);
            } else if most[(i + 1) * wide + j] >= most[i * wide + j + 1] {
                all.push(('-', a[i]));
                i += 1;
            } else {
                all.push(('+', b[j]));
                j += 1;
            }
        }
    }
    all.extend(a[i..].iter().map(|line| ('-', *line)));
    all.extend(b[j..].iter().map(|line| ('+', *line)));
    all.extend(tail.into_iter().map(|line| (' ', line)));
    all
}

/// What to show: the changes with some lines around them. Each part starts with
/// its line number in the new text.
pub fn lines(old: &str, new: &str) -> Vec<String> {
    let all = compare(old, new);
    let mut near = vec![false; all.len()];
    for (at, _) in all.iter().enumerate().filter(|(_, (sign, _))| *sign != ' ') {
        let end = (at + AROUND + 1).min(all.len());
        near[at.saturating_sub(AROUND)..end].fill(true);
    }
    let mut out = Vec::new();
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
            let all = compare(&old, &new);
            let without = |no| -> String {
                let rest = all.iter().filter(|(sign, _)| *sign != no);
                rest.map(|(_, line)| *line).collect()
            };
            assert_eq!((without('+'), without('-')), (old.clone(), new.clone()));
            let a: Vec<&str> = old.split_inclusive('\n').collect();
            let b: Vec<&str> = new.split_inclusive('\n').collect();
            let both = all.iter().filter(|(sign, _)| *sign == ' ').count();
            assert_eq!(both, common(&a, &b), "{old:?} {new:?}");
        }
    }

    #[test]
    fn very_long_texts_are_fast() {
        let text =
            |word: &str| -> String { (0..100_000).map(|n| format!("{word}{n}\n")).collect() };
        let (old, new) = (text("a"), text("b"));
        let start = std::time::Instant::now();
        assert_eq!(lines(&old, &new).len(), 200_001);
        assert!(start.elapsed().as_secs() < 5);
    }
}
