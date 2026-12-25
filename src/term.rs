//! Printing and asking.

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

pub struct Ui {
    pub home: PathBuf,
    real_home: PathBuf,
    pub dry: bool,
    color: bool,
    can_ask: bool,
}

/// A name for the screen: codes for the terminal, line breaks, and characters
/// that turn the direction of the text are written out, like `\u{1b}`.
pub fn plain(name: &str) -> String {
    escape(name, |_| false)
}

/// The last guard, for whole messages: their own line breaks stay.
fn message(text: &str) -> String {
    escape(text, |c| c == '\n')
}

fn escape(text: &str, stays: impl Fn(char) -> bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let turns = matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
        if (c.is_control() || turns) && !stays(c) {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

/// Print without panicking when the reader is gone (`moy s | head`).
fn raw(text: &str) {
    let _ = io::stdout().write_all(text.as_bytes());
}

pub fn err(text: &str) {
    let _ = writeln!(io::stderr(), "{}", message(text));
}

/// Show a path with `~`, where there is no `Ui` at hand: in error messages.
pub fn show(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let real = home.as_ref().and_then(|h| h.canonicalize().ok());
    let homes: Vec<&Path> = [&home, &real].into_iter().flatten().map(|h| &**h).collect();
    tilde(path, &homes)
}

fn tilde(path: &Path, homes: &[&Path]) -> String {
    match homes.iter().find_map(|home| path.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~/{}", plain(&rest.to_string_lossy())),
        None => plain(&path.to_string_lossy()),
    }
}

/// System messages in the same style as ours.
pub fn reason(e: &io::Error) -> String {
    let text = e.to_string().to_lowercase();
    match text.split_once(" (os error ") {
        Some((text, _)) => text.into(),
        None => text,
    }
}

impl Ui {
    pub fn new(dry: bool) -> Result<Ui, String> {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|h| h.is_absolute())
            .ok_or("home folder is not known, set HOME")?;
        let real_home = home.canonicalize().map_err(|e| {
            format!(
                "cannot open {}: {}",
                plain(&home.to_string_lossy()),
                reason(&e)
            )
        })?;
        let stdout_tty = io::stdout().is_terminal();
        Ok(Ui {
            home,
            real_home,
            dry,
            color: stdout_tty && std::env::var_os("NO_COLOR").is_none(),
            // MOY_STDIN=1 reads the answers from a pipe. The tests use it.
            can_ask: (io::stdin().is_terminal() && stdout_tty)
                || std::env::var_os("MOY_STDIN").is_some_and(|v| v == "1"),
        })
    }

    pub fn real_home(&self) -> &Path {
        &self.real_home
    }

    /// The path below the home folder, if it is there.
    pub fn below_home<'a>(&self, path: &'a Path) -> Option<&'a Path> {
        path.strip_prefix(&self.home)
            .or_else(|_| path.strip_prefix(&self.real_home))
            .ok()
    }

    /// Show a path with `~`.
    pub fn show(&self, path: &Path) -> String {
        tilde(path, &[&self.home, &self.real_home])
    }

    pub fn say(&self, text: &str) {
        raw(&format!("{}\n", message(text)));
    }

    /// One line of status or plan: package, word, path.
    pub fn row(&self, width: usize, package: &str, word: &str, path: &str) {
        let paint = match word {
            _ if !self.color => ("", ""),
            "attached" | "attach" => ("\x1b[32m", "\x1b[0m"),
            "conflict" | "choose" => ("\x1b[31m", "\x1b[0m"),
            _ => ("\x1b[33m", "\x1b[0m"),
        };
        // The colors are codes too, so this does not go through `say`.
        raw(&format!(
            "{:width$}   {}{word}{}   {}\n",
            plain(package),
            paint.0,
            paint.1,
            message(path)
        ));
    }

    /// One line of a difference: `+` or `-`, a label, and the text with the
    /// change in the middle, which stands out.
    pub fn change(&self, sign: char, label: &str, parts: [&str; 3]) {
        let (color, strong, end) = match sign {
            _ if !self.color => ("", "", ""),
            '+' => ("\x1b[32m", "\x1b[7m", "\x1b[0m"),
            _ => ("\x1b[31m", "\x1b[7m", "\x1b[0m"),
        };
        let [a, b, c] = parts.map(|text| escape(text, |c| c == '\t'));
        let b = match b.is_empty() {
            true => b,
            false => format!("{strong}{b}{end}{color}"),
        };
        raw(&format!("{color}{sign} {label}{a}{b}{c}{end}\n"));
    }

    pub fn can_ask(&self) -> bool {
        self.can_ask && !self.dry
    }

    /// Ask, and return the chosen word. Its first letter is enough. Enter, end
    /// of input, or nobody to ask all give `default`.
    pub fn ask(&self, words: &[&'static str], default: &'static str) -> &'static str {
        let line: Vec<String> = words
            .iter()
            .map(|word| format!("[{}] {word}", &word[..1]))
            .collect();
        self.say(&line.join("   "));
        if !self.can_ask() {
            self.say(&format!("nobody to ask, {default}"));
            return default;
        }
        loop {
            let Some(answer) = self.read_line() else {
                self.say(default);
                return default;
            };
            let answer = answer.to_lowercase();
            if answer.is_empty() {
                return default;
            }
            if let Some(word) = words.iter().find(|w| answer == **w || answer == w[..1]) {
                return word;
            }
            self.say(&format!("please answer {}", words.join(", ")));
        }
    }

    /// Read one trimmed line. None means end of input.
    fn read_line(&self) -> Option<String> {
        raw("> ");
        let _ = io::stdout().flush();
        let mut line = String::new();
        match io::stdin().lock().read_line(&mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(line.trim().to_string()),
        }
    }
}
