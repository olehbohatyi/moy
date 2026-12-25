//! .moyignore: what moy leaves alone. The syntax is the one of .gitignore, and
//! the answers are the ones of git: a test compares them for many random rules.

use crate::disk;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

pub const NAME: &str = ".moyignore";

/// Files with rules, for moy or for git. They are no configs: never linked and
/// never taken.
pub fn is_rules(name: &OsStr) -> bool {
    name == NAME || name == ".gitignore"
}

/// The .moyignore files of one package.
#[derive(Default)]
pub struct Rules(Vec<File>);

struct File {
    /// The folder it lies in, below the package.
    dir: Vec<u8>,
    rules: Vec<Rule>,
    any_case: bool,
}

impl Rules {
    /// Read the .moyignore in `package/dir`.
    pub fn read(&mut self, package: &Path, dir: &Path) -> Result<(), String> {
        let file = package.join(dir).join(NAME);
        let text = fs::read(&file).map_err(|e| disk::at(&file, e))?;
        // macOS finds a file in any case, so a rule does too.
        self.add(dir, &text, cfg!(target_os = "macos"));
        Ok(())
    }

    fn add(&mut self, dir: &Path, text: &[u8], any_case: bool) {
        let text = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(text);
        let lines = text.split(|b| *b == b'\n');
        self.0.push(File {
            dir: dir.as_os_str().as_bytes().into(),
            rules: lines.filter_map(|l| Rule::new(l, any_case)).collect(),
            any_case,
        });
    }

    /// Is this path, below home or below the package, to be left alone? A
    /// folder has to end with a slash.
    pub fn ignored(&self, path: &Path) -> bool {
        if self.0.is_empty() {
            return false;
        }
        let path = path.as_os_str().as_bytes();
        let (path, is_dir) = match path.strip_suffix(b"/") {
            Some(path) => (path, true),
            None => (path, false),
        };
        // What is in an ignored folder is ignored, whatever other rules say.
        slashes(path).any(|at| self.decide(&path[..at], true)) || self.decide(path, is_dir)
    }

    /// The nearest file with a rule for this path decides, and in it the last
    /// such rule.
    fn decide(&self, path: &[u8], is_dir: bool) -> bool {
        let above = slashes(path).rev().map(|at| (&path[..at], &path[at + 1..]));
        let rule = above.chain([(&b""[..], path)]).find_map(|(dir, sub)| {
            let alike = |f: &&File| f.any_case && f.dir.eq_ignore_ascii_case(dir);
            let mut files = self.0.iter();
            let same = files.clone().find(|f| f.dir == dir);
            let file = same.or_else(|| files.find(alike))?;
            file.rules.iter().rev().find(|r| r.fits(sub, is_dir))
        });
        rule.is_some_and(|r| !r.negated)
    }
}

fn slashes(path: &[u8]) -> impl DoubleEndedIterator<Item = usize> + '_ {
    (0..path.len()).filter(|at| path[*at] == b'/')
}

/// One line.
struct Rule {
    negated: bool,
    only_dir: bool,
    /// Without a slash a rule is about the last name, at any depth.
    only_name: bool,
    any_case: bool,
    parts: Vec<Part>,
}

enum Part {
    Byte(u8),
    /// `?`, not a slash
    Any,
    /// `[a-z]`, never a slash
    Set(Box<[bool; 256]>),
    /// `*`, not over a slash
    Star,
    /// `**`, over slashes too
    Stars,
    /// The next two parts may be left out: `**/` is this, `Stars` and a slash.
    Maybe,
}

impl Rule {
    /// None if the line has no rule, or one that never fits, like `[a`.
    fn new(line: &[u8], any_case: bool) -> Option<Rule> {
        if line.is_empty() || line[0] == b'#' {
            return None;
        }
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        // For git a line ends there.
        let line = trimmed(line.split(|b| *b == 0).next()?);
        let (negated, line) = match line.strip_prefix(b"!") {
            Some(rest) => (true, rest),
            None => (false, line),
        };
        let (only_dir, line) = match line.strip_suffix(b"/") {
            Some(rest) => (true, rest),
            None => (false, line),
        };
        let only_name = !line.contains(&b'/');
        let line = line.strip_prefix(b"/").unwrap_or(line);

        let fold = |b: &u8| if any_case { b.to_ascii_lowercase() } else { *b };
        let mut parts = Vec::new();
        let mut at = 0;
        while let Some(byte) = line.get(at) {
            at += 1;
            match byte {
                b'\\' => {
                    parts.push(Part::Byte(*line.get(at)?));
                    at += 1;
                }
                b'?' => parts.push(Part::Any),
                b'[' => {
                    let (set, end) = set(line, at, any_case)?;
                    parts.push(Part::Set(Box::new(set)));
                    at = end;
                }
                b'*' => {
                    let start = at - 1;
                    while line.get(at) == Some(&b'*') {
                        at += 1;
                    }
                    let whole = at - start > 1 && (start == 0 || line[start - 1] == b'/');
                    let next = &line[at..];
                    if whole && next.starts_with(b"/") {
                        parts.extend([Part::Maybe, Part::Stars, Part::Byte(b'/')]);
                        at += 1;
                    } else if whole && (next.is_empty() || next.starts_with(b"\\/")) {
                        parts.push(Part::Stars);
                    } else {
                        parts.push(Part::Star);
                    }
                }
                _ => parts.push(Part::Byte(fold(byte))),
            }
        }
        Some(Rule {
            negated,
            only_dir,
            only_name,
            any_case,
            parts,
        })
    }

    /// `path` is below the folder of the file with this rule.
    fn fits(&self, path: &[u8], is_dir: bool) -> bool {
        if self.only_dir && !is_dir {
            return false;
        }
        let name = slashes(path).next_back().map_or(0, |at| at + 1);
        let text = if self.only_name { &path[name..] } else { path };

        // All places in the rule that the text so far can lead to. Unlike
        // trying one after the other, this is fast for any rule.
        let end = self.parts.len();
        let mut now = vec![false; end + 1];
        let mut next = now.clone();
        now[0] = true;
        self.go_on(&mut now);
        for byte in text {
            let byte = if self.any_case {
                byte.to_ascii_lowercase()
            } else {
                *byte
            };
            next.fill(false);
            for (at, part) in self.parts.iter().enumerate().filter(|(at, _)| now[*at]) {
                match part {
                    Part::Byte(b) => next[at + 1] |= *b == byte,
                    Part::Any => next[at + 1] |= byte != b'/',
                    Part::Set(set) => next[at + 1] |= set[usize::from(byte)],
                    Part::Star => next[at] |= byte != b'/',
                    Part::Stars => next[at] = true,
                    Part::Maybe => {}
                }
            }
            self.go_on(&mut next);
            if !next.contains(&true) {
                return false;
            }
            std::mem::swap(&mut now, &mut next);
        }
        now[end]
    }

    /// Add the places that are reached without any text.
    fn go_on(&self, places: &mut [bool]) {
        for (at, part) in self.parts.iter().enumerate() {
            if places[at] {
                match part {
                    Part::Star | Part::Stars => places[at + 1] = true,
                    Part::Maybe => (places[at + 1], places[at + 3]) = (true, true),
                    _ => {}
                }
            }
        }
    }
}

/// Spaces at the end do not count, unless there is a `\` before them.
fn trimmed(line: &[u8]) -> &[u8] {
    let mut end = 0;
    let mut at = 0;
    while at < line.len() {
        match line[at] {
            b' ' => {}
            b'\\' if at + 1 == line.len() => return line,
            b'\\' => {
                at += 1;
                end = at + 1;
            }
            _ => end = at + 1,
        }
        at += 1;
    }
    &line[..end]
}

/// The bytes that `[...]` stands for, and the place after it. `at` is the place
/// after the `[`. None if it has no end, or a class nobody knows.
fn set(rule: &[u8], mut at: usize, any_case: bool) -> Option<([bool; 256], usize)> {
    let get = |at: usize| rule.get(at).copied();
    let mut set = [false; 256];
    let negated = matches!(get(at)?, b'!' | b'^');
    at += usize::from(negated);
    let mut last = None;
    // A `]` right at the start is one of the bytes.
    let mut byte = get(at)?;
    loop {
        let mut this = Some(byte);
        match (byte, last) {
            (b'\\', _) => {
                at += 1;
                this = Some(get(at)?);
                set[usize::from(get(at)?)] = true;
            }
            (b'-', Some(from)) if get(at + 1)? != b']' => {
                at += 1;
                if get(at)? == b'\\' {
                    at += 1;
                }
                for b in from..=get(at)? {
                    set[usize::from(b)] = true;
                    set[usize::from(b.to_ascii_lowercase())] |= any_case;
                }
                this = None;
            }
            (b'[', _) if get(at + 1)? == b':' => {
                let name = rule[at + 2..].split(|b| *b == b']').next()?;
                let end = at + 2 + name.len();
                get(end)?;
                if let Some(name) = name.strip_suffix(b":") {
                    let class = class(name, any_case)?;
                    (0..=255).for_each(|b: u8| set[usize::from(b)] |= class(&b));
                    at = end;
                    this = None;
                } else {
                    set[usize::from(byte)] = true;
                }
            }
            _ => set[usize::from(byte)] = true,
        }
        last = this;
        at += 1;
        byte = get(at)?;
        if byte == b']' {
            break;
        }
    }
    set.iter_mut().for_each(|b| *b ^= negated);
    set[usize::from(b'/')] = false;
    Some((set, at + 1))
}

/// `[:alpha:]` and the others.
fn class(name: &[u8], any_case: bool) -> Option<fn(&u8) -> bool> {
    Some(match name {
        b"alnum" => u8::is_ascii_alphanumeric,
        b"alpha" => u8::is_ascii_alphabetic,
        b"blank" => |b| matches!(b, b' ' | b'\t'),
        b"cntrl" => u8::is_ascii_control,
        b"digit" => u8::is_ascii_digit,
        b"graph" => u8::is_ascii_graphic,
        b"lower" => u8::is_ascii_lowercase,
        b"print" => |b| matches!(b, b' '..=b'~'),
        b"punct" => u8::is_ascii_punctuation,
        b"space" => |b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'),
        b"upper" if any_case => u8::is_ascii_alphabetic,
        b"upper" => u8::is_ascii_uppercase,
        b"xdigit" => u8::is_ascii_hexdigit,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};

    /// Always the same numbers for the same start.
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 16) as usize % n
        }

        fn join(&mut self, from: &[&str], most: usize) -> String {
            let n = self.below(most) + 1;
            (0..n).map(|_| from[self.below(from.len())]).collect()
        }
    }

    impl Dice {
        /// Short rules fit often, and `!` only matters after one that fits.
        fn rule(&mut self) -> String {
            let not = ["", "", "!"][self.below(3)];
            if self.below(3) == 0 {
                return not.to_string() + WHOLE[self.below(WHOLE.len())];
            }
            let most = [1, 2, 3, 6][self.below(4)];
            let slash = ["", "", "", "/"][self.below(4)];
            not.to_string() + &self.join(RULE, most) + slash
        }
    }

    /// Rules where a mistake is easy.
    const WHOLE: &[&str] = &[
        "a/**/b", "a/**", "**/b", "a**/b", "/a/*", "a/*/b", "/a[!c]b", "/a[+-a]b", "*[!c]*",
        "/*/b", "a/b", "/b", "*/a/**/b", "/a?b", "a\\/b", "**", "b/", "*b", "a*", "a/b/**/a",
    ];
    #[rustfmt::skip]
    const RULE: &[&str] = &[
        "a", "a", "b", "b", "c", "A", "B", "/", "/", "/", "*", "*", "**", "**", "**/", "/**",
        "?", "!", "#", "\\", " ", "-", ".", "]", "[", "[ab]", "[!a]", "[^b]", "[a-c]", "[A-B]",
        "[]a]", "[a-]", "[\\]b]", "[[:alpha:]]", "[[:upper:]b]", "[![:space:]]", "[[:punct:]]",
        "[[:x:]]", "[[:a]", "[+--]", "\u{439}", "\r", "\t",
    ];
    const NAME_PARTS: &[&str] = &[
        "a", "a", "a", "b", "b", "b", "c", "A", "B", "!", "#", "\\", " ", "-", ".x", "]", "[",
        "\u{439}", "\r",
    ];

    /// `a**/b` is `a*/b`: only next to slashes `**` goes through folders. Old
    /// versions of git, like the one of Apple, get this wrong if nothing
    /// special is before it.
    fn is_misread(rule: &str) -> bool {
        let rule = rule.strip_prefix('!').unwrap_or(rule);
        let special = rule.find(['*', '?', '[', '\\']).unwrap_or(0);
        special > 0 && rule[special..].starts_with("**") && !rule[..special].ends_with('/')
    }

    /// Git gets a folder without the slash, and sees on the disk what it is.
    fn bare(path: &Path) -> &[u8] {
        let path = path.as_os_str().as_bytes();
        path.strip_suffix(b"/").unwrap_or(path)
    }

    /// Many small folders in one repository, each with rules of its own, and
    /// git is asked once. Returns the number of ignored and of other paths.
    fn compare(start: u64, cases: usize, any_case: bool) -> (usize, usize) {
        let temp = std::env::temp_dir().join(format!(
            "moy-rules-{}-{start}-{any_case}",
            std::process::id()
        ));
        let (git, tree) = (temp.join("git"), temp.join("tree"));
        fs::create_dir_all(git.join("objects")).unwrap();
        fs::create_dir_all(git.join("refs")).unwrap();
        fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        let mut dice = Dice(start);
        let mut asked: Vec<(PathBuf, bool, String)> = Vec::new();
        // Is it an old git?
        fs::create_dir_all(tree.join("old")).unwrap();
        fs::write(tree.join("old/.gitignore"), "a**/b").unwrap();
        let old = Path::new("old/a/x/b");
        asked.push((old.into(), false, String::new()));
        let mut misread = std::collections::HashSet::new();
        for case in 0..cases {
            let mut rules = Rules::default();
            let mut told = String::new();
            let top = tree.join(case.to_string());
            for dir in ["", "a", "a/b"] {
                if !dir.is_empty() && dice.below(3) > 0 {
                    continue;
                }
                let lines: Vec<String> = (0..=dice.below(5)).map(|_| dice.rule()).collect();
                if lines.iter().any(|l| l.split('\n').any(is_misread)) {
                    misread.insert(PathBuf::from(case.to_string()));
                }
                let text = lines.join("\n");
                fs::create_dir_all(top.join(dir)).unwrap();
                fs::write(top.join(dir).join(".gitignore"), &text).unwrap();
                rules.add(Path::new(dir), text.as_bytes(), any_case);
                told += &format!("{dir:?}: {text:?} ");
            }
            for _ in 0..12 {
                let most = [1, 1, 2][dice.below(3)];
                let mut names: Vec<String> = (0..=dice.below(4))
                    .map(|_| dice.join(NAME_PARTS, most))
                    .collect();
                // Often into a folder with rules of its own.
                let inside = ["", "", "a", "a/b"][dice.below(4)];
                names.splice(0..0, inside.split_terminator('/').map(String::from));
                if any_case != cfg!(target_os = "macos")
                    && names.iter().any(|n| n == "A" || n == "B")
                {
                    // The disk may take this for the folder `a` or `b`, or not,
                    // whatever git is told.
                    continue;
                }
                let mut path = PathBuf::from(names.join("/"));
                if dice.below(3) == 0 {
                    path.push("");
                    fs::create_dir_all(top.join(&path)).unwrap();
                } else if top.join(&path).exists() {
                    // A folder of another path here.
                    path.push("");
                }
                asked.push((
                    Path::new(&case.to_string()).join(&path),
                    rules.ignored(&path),
                    told.clone(),
                ));
            }
        }
        // A folder may have been made after a file of the same name was asked.
        asked.retain(|(path, ..)| {
            path.as_os_str().as_bytes().ends_with(b"/") || !tree.join(path).exists()
        });

        let mut child = Command::new("git")
            .args(["-c", "core.excludesFile=/dev/null"])
            .args(["-c", &format!("core.ignoreCase={any_case}")])
            .args(["check-ignore", "-z", "--stdin"])
            .current_dir(&tree)
            .env("GIT_DIR", &git)
            .env("GIT_WORK_TREE", &tree)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let text: Vec<u8> = asked
            .iter()
            .flat_map(|(path, ..)| [bare(path), b"\0"].concat())
            .collect();
        let writer = std::thread::spawn(move || stdin.write_all(&text));
        let done = child.wait_with_output().unwrap();
        writer.join().unwrap().unwrap();
        assert!(done.status.success(), "{:?}", done.status);
        let git_says: std::collections::HashSet<&[u8]> = done.stdout.split(|b| *b == 0).collect();
        let _ = fs::remove_dir_all(&temp);

        if git_says.contains(bare(old)) {
            asked.retain(|(path, ..)| !misread.iter().any(|case: &PathBuf| path.starts_with(case)));
            asked.retain(|(path, ..)| path != old);
        }
        let wrong: Vec<String> = asked
            .iter()
            .filter(|(path, ours, _)| git_says.contains(bare(path)) != *ours)
            .map(|(path, ours, told)| format!("{path:?} moy: {ours} {told}"))
            .collect();
        assert!(
            wrong.is_empty(),
            "any case: {any_case}, {} of {} are wrong:\n{}",
            wrong.len(),
            asked.len(),
            wrong[..wrong.len().min(12)].join("\n")
        );
        let ignored = asked.iter().filter(|(_, ours, _)| *ours).count();
        (ignored, asked.len() - ignored)
    }

    #[test]
    fn answers_like_git() {
        // More of them: MOY_RULES=20000 cargo test answers_like_git
        let more = std::env::var("MOY_RULES").ok().and_then(|n| n.parse().ok());
        let start = std::env::var("MOY_START").ok().and_then(|n| n.parse().ok());
        for any_case in [true, false] {
            let (ignored, others) = compare(start.unwrap_or(7), more.unwrap_or(200), any_case);
            // Or the test tells nothing.
            assert!(
                ignored * 10 > others && others * 10 > ignored,
                "{ignored} {others}"
            );
        }
    }

    #[test]
    fn two_stars_go_through_folders_only_next_to_slashes() {
        for (rule, yes, no) in [
            ("a**/b", "ax/b", "a/x/b"),
            ("a/**/b", "a/x/y/b", "ax/b"),
            ("**/a/b", "x/y/a/b", "x/a/y/b"),
            ("a/**", "a/x/y", "x/a/y"),
        ] {
            let mut rules = Rules::default();
            rules.add(Path::new(""), rule.as_bytes(), true);
            assert!(rules.ignored(Path::new(yes)), "{rule} {yes}");
            assert!(!rules.ignored(Path::new(no)), "{rule} {no}");
        }
    }

    #[test]
    fn a_line_ends_at_a_zero_byte() {
        let mut rules = Rules::default();
        rules.add(Path::new(""), b"key\0junk", true);
        assert!(rules.ignored(Path::new("key")));
    }

    #[test]
    fn two_folders_that_differ_in_case_have_their_own_rules() {
        let mut rules = Rules::default();
        rules.add(Path::new("A"), b"x", true);
        rules.add(Path::new("a"), b"secret", true);
        assert!(rules.ignored(Path::new("a/secret")) && rules.ignored(Path::new("A/x")));
        assert!(!rules.ignored(Path::new("a/x")));
    }

    #[test]
    fn a_rule_with_many_stars_is_fast() {
        let mut rules = Rules::default();
        let text = format!("{}b\n{}b", "*a".repeat(500), "**/a/".repeat(500));
        rules.add(Path::new(""), text.as_bytes(), true);
        assert!(!rules.ignored(Path::new(&"a".repeat(2000))));
        assert!(!rules.ignored(Path::new(&"a/".repeat(200))));
    }
}
