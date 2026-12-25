//! Runs the real program in a made-up home folder.

use std::fs;
use std::io::Write;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

struct Home(PathBuf);

struct Ran {
    code: i32,
    out: String,
}

impl Home {
    /// An empty home folder.
    fn bare() -> Home {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("moy-test-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Home(dir.canonicalize().unwrap())
    }

    /// With ~/.dotfiles and these files in it, and moy configured.
    fn with(files: &[(&str, &str)]) -> Home {
        let home = Home::fresh(files);
        let ran = home.moy("c ~/.dotfiles");
        assert_eq!(ran.code, 0, "{}", ran.out);
        home
    }

    /// The same, before the first run.
    fn fresh(files: &[(&str, &str)]) -> Home {
        let home = Home::bare();
        fs::create_dir(home.at(".dotfiles")).unwrap();
        for (path, text) in files {
            home.write(&format!(".dotfiles/{path}"), text);
        }
        home
    }

    fn at(&self, path: &str) -> PathBuf {
        self.0.join(path)
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.at(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.at(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    fn exists(&self, path: &str) -> bool {
        fs::symlink_metadata(self.at(path)).is_ok()
    }

    fn is_link(&self, path: &str) -> bool {
        self.at(path).is_symlink()
    }

    fn moy(&self, args: &str) -> Ran {
        self.run(args, None)
    }

    /// Attach everything, then give these answers.
    fn all(&self, answers: &str) -> Ran {
        self.answer("a", &format!("okay\n{answers}"))
    }

    /// Give these answers, one per line.
    fn answer(&self, args: &str, answers: &str) -> Ran {
        self.run(args, Some(answers))
    }

    fn run(&self, args: &str, answers: Option<&str>) -> Ran {
        self.run_in(&self.0, args, answers)
    }

    fn run_in(&self, folder: &Path, args: &str, answers: Option<&str>) -> Ran {
        let mut command = Command::new(env!("CARGO_BIN_EXE_moy"));
        command
            .args(args.split_whitespace())
            .env("HOME", &self.0)
            .env_remove("MOY_STDIN")
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if answers.is_some() {
            command.env("MOY_STDIN", "1");
        }
        let mut child = command.spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let _ = stdin.write_all(answers.unwrap_or("").as_bytes());
        drop(stdin);
        let done = child.wait_with_output().unwrap();
        let out = String::from_utf8_lossy(&done.stdout) + String::from_utf8_lossy(&done.stderr);
        assert!(!out.contains("panicked"), "{out}");
        // moy writes in small letters. The tests use no others in file names it shows.
        assert!(!out.chars().any(char::is_uppercase), "{out}");
        Ran {
            code: done.status.code().unwrap(),
            out: out.into_owned(),
        }
    }

    /// Everything on disk: path, kind, rights, content.
    fn snapshot(&self) -> Vec<String> {
        fn walk(dir: &Path, all: &mut Vec<String>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let meta = fs::symlink_metadata(&path).unwrap();
                let what = if meta.is_symlink() {
                    format!("-> {}", fs::read_link(&path).unwrap().display())
                } else if meta.is_dir() {
                    walk(&path, all);
                    "folder".into()
                } else {
                    fs::read_to_string(&path).unwrap()
                };
                let mode = meta.permissions().mode();
                all.push(format!("{} {mode:o} {what}", path.display()));
            }
        }
        let mut all = Vec::new();
        walk(&self.0, &mut all);
        all.sort();
        all
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn has(ran: &Ran, text: &str) {
    let flat = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        flat(&ran.out).contains(&flat(text)),
        "no {text:?} in:\n{}",
        ran.out
    );
}

// ----------------------------------------------------------- help and config

#[test]
fn help_is_one_block() {
    let home = Home::with(&[]);
    let version = env!("CARGO_PKG_VERSION");
    let help = home.moy("").out;
    let expected = [
        &format!("stable: moy @ {version}"),
        "folder: ~/.dotfiles",
        "",
        "moy a [name] attach",
        "moy d [name] detach",
        "moy s [name] status",
        "moy c [path] config",
        "",
        "moy a / d --dry-run",
    ];
    assert_eq!(help.lines().collect::<Vec<_>>(), expected);
    if version.len() == 5 {
        assert!(help.lines().all(|l| l.is_empty() || l.len() == 19));
    }
}

#[test]
fn first_run() {
    // Whatever the command, moy offers ~/.dotfiles.
    let home = Home::fresh(&[("zsh/.zshrc", "z")]);
    let before = home.snapshot();
    for args in ["a", "s", "a zsh"] {
        let ran = home.answer(args, "\n");
        assert_eq!(ran.code, 2);
        has(&ran, "config ~/.dotfiles? [o] okay [s] skip");
        has(&ran, "start: moy c [path]");
        assert_eq!(home.moy(args).code, 1);
        assert_eq!(home.snapshot(), before, "{args}");
    }
    // Alone, moy shows the help in any case. Where there is nothing to detach,
    // and for the help itself, it does not ask.
    let ran = home.answer("", "\n");
    has(&ran, "config ~/.dotfiles? [o] okay [s] skip");
    has(&ran, "folder: not set yet moy a [name] attach");
    assert_eq!(ran.code, 2);
    for (args, code) in [("--help", 0), ("-h", 0), ("d", 1), ("d zsh", 1)] {
        let ran = home.answer(args, "o\n");
        assert_eq!(ran.code, code, "{args}");
        assert!(!ran.out.contains("okay"), "{args} {}", ran.out);
    }
    has(&home.moy("d"), "no config found yet start: moy c");
    assert_eq!(home.snapshot(), before);
    // After okay the command goes on.
    let ran = home.answer("s", "o\n");
    has(&ran, "zsh detached ~/.zshrc");
    assert!(home.is_link(".config/moy/moy.toml") && !home.exists(".zshrc"));
    assert!(!home.moy("s").out.contains("config ~/.dotfiles?"));

    // No ~/.dotfiles: ~/.dots is not looked for.
    let home = Home::bare();
    home.write(".dots/zsh/.zshrc", "z");
    let ran = home.answer("s", "o\n");
    assert_eq!(ran.code, 1);
    has(&ran, "missing ~/.dotfiles");
    let ran = home.answer("", "o\n");
    assert_eq!(ran.code, 0);
    has(&ran, "folder: not set yet");
}

#[test]
fn config_elsewhere() {
    let home = Home::bare();
    home.write("work/conf/zsh/.zshrc", "z");

    // Not home itself: every folder in it would be a package.
    for path in ["~", "/", "~/work/conf/zsh/.zshrc"] {
        assert_eq!(home.moy(&format!("c {path}")).code, 1, "{path}");
    }
    assert_eq!(home.answer("c", "o\n").code, 1);
    assert!(!home.exists("moy"));

    assert_eq!(home.moy("c ~/work/conf").code, 0);
    assert_eq!(home.all("").code, 0);
    assert_eq!(home.read(".zshrc"), "z");
    assert_eq!(home.moy("c").out, "folder: ~/work/conf\n");
    assert_eq!(home.moy("c ~/work/conf").code, 0);
    has(&home.moy("c ~/work"), "first detach: moy d");

    // A new folder is only made after okay.
    let home = Home::bare();
    assert_eq!(home.answer("c ~/new", "\n").code, 2);
    assert!(!home.exists("new"));
    let ran = home.answer("config ~/new", "o\n");
    has(&ran, "create ~/new?");
    assert_eq!(ran.code, 0);
    assert!(home.exists("new/moy/.config/moy/moy.toml"));
}

#[test]
fn config_in_the_current_folder() {
    let home = Home::fresh(&[("zsh/.zshrc", "z")]);
    let folder = home.at(".dotfiles");
    let ran = home.run_in(&folder, "c", Some("\n"));
    assert!(
        ran.out
            .starts_with("config ~/.dotfiles?\n[o] okay   [s] skip\n")
    );
    assert!(!home.exists(".config"));
    assert_eq!(home.run_in(&folder, "c", Some("o\n")).code, 0);
    assert!(home.is_link(".config/moy/moy.toml") && !home.is_link(".config/moy"));
}

#[test]
fn config_after_the_folder_was_moved() {
    let home = Home::with(&[("zsh/.zshrc", "z")]);
    fs::rename(home.at(".dotfiles"), home.at("moved")).unwrap();
    has(&home.moy("s"), "missing ~/.dotfiles");
    assert_eq!(home.moy("c ~/moved").code, 0);
    has(&home.moy(""), "folder: ~/moved");
}

#[test]
fn a_moy_toml_in_the_system_is_kept() {
    let home = Home::fresh(&[("i3/.i3", "i")]);
    let toml = "[skip]\nmacos = [\"i3\"]\nlinux = [\"i3\"]\n";
    home.write(".config/moy/moy.toml", toml);
    assert_eq!(home.moy("c ~/.dotfiles").code, 0);
    assert_eq!(home.read(".dotfiles/moy/.config/moy/moy.toml"), toml);
    assert!(!home.moy("s").out.contains("i3"));
}

#[test]
fn a_user_called_moy() {
    let base = Home::bare();
    let home = Home(base.at("moy"));
    home.write(".dotfiles/zsh/.zshrc", "z");
    home.write(".config/moy/moy.toml", "");
    has(&home.moy("s"), "no config found yet");
}

// ------------------------------------------------------------------- attach

#[test]
fn new_computer() {
    let home = Home::with(&[
        ("zsh/.zshrc", "z"),
        ("zsh/.zshenv", "e"),
        ("nvim/.config/nvim/init.lua", "n"),
        ("starship/.config/starship.toml", "s"),
        ("abc/.abc/one/two", "2"),
        ("README.md", "not a package"),
        (".git/config", "not a package"),
    ]);
    let ran = home.answer("a", "okay\n");
    assert_eq!(ran.code, 0, "{}", ran.out);
    has(&ran, "zsh detached ~/.zshrc");
    has(&ran, "attach all of them? [o] okay [s] skip");
    has(&ran, "zsh attached ~/.zshrc");
    for path in [
        ".zshrc",
        ".zshenv",
        ".config/nvim/init.lua",
        ".config/starship.toml",
        ".abc/one/two",
        ".config/moy/moy.toml",
    ] {
        assert!(home.is_link(path), "{path}");
    }
    for path in [".config", ".config/nvim", ".abc", ".abc/one", ".config/moy"] {
        assert!(!home.is_link(path), "{path}");
    }
    assert_eq!(home.read(".config/nvim/init.lua"), "n");
    assert!(!home.exists("README.md") && !home.exists(".git"));

    // Again: nothing to ask, nothing changes.
    let before = home.snapshot();
    let ran = home.moy("a");
    assert_eq!(ran.code, 0);
    assert!(!ran.out.contains("attach all"));
    assert_eq!(home.snapshot(), before);
}

#[test]
fn attach_all_needs_okay() {
    let home = Home::with(&[("zsh/.zshrc", "z")]);
    let before = home.snapshot();
    for ran in [
        home.moy("a"),
        home.answer("a", "\n"),
        home.answer("a", "skip\n"),
    ] {
        assert_eq!(ran.code, 2);
        assert_eq!(home.snapshot(), before);
    }
}

#[test]
fn one_package_only() {
    let home = Home::with(&[("zsh/.zshrc", "z"), ("git/.gitconfig", "g")]);
    let ran = home.moy("attach zsh/");
    assert_eq!(ran.code, 0);
    assert_eq!(ran.out, "zsh   attached   ~/.zshrc\n");
    assert!(home.is_link(".zshrc") && !home.exists(".gitconfig"));
    let ran = home.moy("a nope");
    assert_eq!(ran.code, 1);
    has(&ran, "no package nope");
    assert_eq!(home.moy("a ../x").code, 1);
}

#[test]
fn conflict_with_a_file() {
    let home = Home::with(&[("zsh/.zshrc", "mine"), ("zsh/.zshenv", "e")]);
    home.write(".zshrc", "old");

    // Nobody to ask, Enter, and skip all leave the file, but attach the rest.
    for ran in [home.moy("a zsh"), home.all("\n"), home.all("skip\n")] {
        assert_eq!(ran.code, 2, "{}", ran.out);
        assert_eq!(home.read(".zshrc"), "old");
        assert!(!home.is_link(".zshrc") && home.is_link(".zshenv"));
    }
    let ran = home.answer("a zsh", "what\nb\n");
    assert_eq!(ran.code, 0, "{}", ran.out);
    has(
        &ran,
        "~/.zshrc already exists [d] diff [t] take [b] back [s] skip",
    );
    has(&ran, "type a letter above");
    has(&ran, "the old one is ~/.zshrc.back");
    assert_eq!(home.read(".zshrc"), "mine");
    assert_eq!(home.read(".zshrc.back"), "old");
}

#[test]
fn take_puts_the_newer_file_into_the_package() {
    let home = Home::with(&[("zsh/.zshrc", "old")]);
    home.write(".zshrc", "newer");
    fs::set_permissions(home.at(".zshrc"), fs::Permissions::from_mode(0o700)).unwrap();
    home.write(".zshrc.back", "first");
    let ran = home.all("t\n");
    assert_eq!(ran.code, 0, "{}", ran.out);
    has(&ran, "zsh attached ~/.zshrc");
    has(&ran, "the old one is ~/.zshrc.back.2");
    assert!(home.is_link(".zshrc"));
    let ours = home.at(".dotfiles/zsh/.zshrc");
    assert_eq!(fs::read_to_string(&ours).unwrap(), "newer");
    assert_eq!(
        fs::metadata(&ours).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(home.read(".zshrc.back"), "first");
    assert_eq!(home.read(".zshrc.back.2"), "old");
    // Nothing else is left in the package.
    assert_eq!(fs::read_dir(home.at(".dotfiles/zsh")).unwrap().count(), 1);

    // The version of the package can come back.
    assert_eq!(home.answer("d zsh", "undo\n").code, 0);
    assert_eq!(home.read(".zshrc"), "old");
    assert_eq!(home.read(".dotfiles/zsh/.zshrc"), "newer");
}

#[test]
fn a_failed_take_changes_nothing() {
    for closed in [".abc", ".dotfiles/abc/.abc"] {
        let home = Home::with(&[("abc/.abc/x", "old")]);
        home.write(".abc/x", "newer");
        let lock =
            |mode| fs::set_permissions(home.at(closed), fs::Permissions::from_mode(mode)).unwrap();
        let before = home.snapshot();
        lock(0o555);
        // Root ignores rights, then there is nothing to test.
        let root = fs::write(home.at(closed).join("probe"), "").is_ok();
        let ran = home.answer("a abc", "t\nr\nu\n");
        lock(0o755);
        if root {
            return;
        }
        assert_eq!(ran.code, 1, "{}", ran.out);
        assert_eq!(ran.out.matches("could not take ~/.abc/x").count(), 2);
        assert_eq!(home.snapshot(), before, "{closed}");
        assert_eq!(home.answer("a abc", "t\n").code, 0);
        assert_eq!(home.read(".dotfiles/abc/.abc/x"), "newer");
    }
}

#[test]
fn diff_shows_the_difference_and_asks_again() {
    let home = Home::with(&[("zsh/.zshrc", "a\n\tb\nc\n")]);
    home.write(".zshrc", "a\n\tx\u{1b}[31m\nc");
    let before = home.snapshot();
    let ran = home.answer("a zsh", "d\nd\n\n");
    assert_eq!(ran.code, 2);
    let expected = [
        "- dots   ~/.dotfiles/zsh/.zshrc",
        "+ home   ~/.zshrc",
        "",
        "-  2     \tb",
        "-  3     c",
        "+  2     \tx\\u{1b}[31m",
        "+  3     c   (no line break after)",
        "",
        "[d] diff",
    ];
    assert_eq!(
        ran.out.matches(&expected.join("\n")).count(),
        2,
        "{}",
        ran.out
    );
    assert_eq!(ran.out.matches("[d] diff   [t] take").count(), 3);
    assert_eq!(home.snapshot(), before);

    // Then one of the others.
    assert_eq!(home.answer("a zsh", "d\nt\n").code, 0);
    assert!(home.is_link(".zshrc"));
}

#[test]
fn diff_shows_ten_lines() {
    let text = |word: &str| -> String { (0..9).map(|n| format!("{word}{n}\n")).collect() };
    let home = Home::with(&[("zsh/.zshrc", &(text("a") + "same\n"))]);
    home.write(".zshrc", &(text("b") + "same\nmore\n"));
    let ran = home.answer("a zsh", "d\n");
    has(
        &ran,
        "-  9     a8\n+  1     b0\n\n         9 more changed lines\n\n[d] diff",
    );
    assert!(
        !ran.out.contains("b1") && !ran.out.contains("same"),
        "{}",
        ran.out
    );
}

#[test]
fn what_is_no_file_cannot_be_compared() {
    // Reading a pipe would wait forever.
    let home = Home::with(&[("app/.pipe", "mine")]);
    let made = Command::new("mkfifo").arg(home.at(".pipe")).status();
    assert!(made.unwrap().success());
    let ran = home.answer("a app", "s\n");
    assert_eq!(ran.code, 2, "{}", ran.out);
    has(&ran, "~/.pipe already exists [b] back [s] skip");
}

#[test]
fn diff_of_what_is_no_text() {
    let home = Home::with(&[("app/.data", "a\0b"), ("zsh/.zshrc", "same")]);
    home.write(".data", "a\0bcd");
    home.write(".zshrc", "same");
    fs::set_permissions(home.at(".zshrc"), fs::Permissions::from_mode(0o755)).unwrap();
    has(
        &home.answer("a app", "d\n"),
        "- dots ~/.dotfiles/app/.data 3 bytes + home ~/.data 5 bytes these are not texts",
    );
    has(&home.answer("a zsh", "d\n"), "only rights changed");
}

#[test]
fn backups_are_never_overwritten() {
    let home = Home::with(&[("zsh/.zshrc", "mine")]);
    home.write(".zshrc", "second");
    home.write(".zshrc.back", "first");
    assert_eq!(home.all("back\n").code, 0);
    assert_eq!(home.read(".zshrc.back"), "first");
    assert_eq!(home.read(".zshrc.back.2"), "second");
}

#[test]
fn same_content_needs_no_question() {
    let home = Home::with(&[("zsh/.zshrc", "same"), ("abc/.abc/x", "same")]);
    home.write(".zshrc", "same");
    home.write(".abc/x", "same");
    let ran = home.all("");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert!(home.is_link(".zshrc") && home.is_link(".abc/x"));
    assert!(!home.exists(".zshrc.back") && !home.exists(".abc/x.back"));
}

#[test]
fn a_folder_with_other_files_is_no_conflict() {
    let home = Home::with(&[("abc/.abc/config", "mine"), ("abc/.abc/both", "b")]);
    home.write(".abc/config", "old");
    home.write(".abc/both", "b");
    home.write(".abc/cache/junk", "j");

    // Only the file that differs is a question.
    let ran = home.all("b\n");
    assert_eq!(ran.code, 0, "{}", ran.out);
    has(
        &ran,
        "~/.abc/config already exists [d] diff [t] take [b] back [s] skip",
    );
    assert_eq!(home.read(".abc/config"), "mine");
    assert_eq!(home.read(".abc/config.back"), "old");
    assert!(home.is_link(".abc/both") && !home.is_link(".abc"));

    // What the program writes stays out of the dotfiles folder.
    home.write(".abc/cache/more", "m");
    assert_eq!(home.read(".abc/cache/junk"), "j");
    assert!(!home.exists(".dotfiles/abc/.abc/cache"));
    has(&home.moy("s"), "found new in ~/.abc: cache");
}

#[test]
fn a_folder_where_a_file_should_be() {
    for path in [".rc", ".config/moy/moy.toml"] {
        let home = Home::fresh(&[("abc/.rc", "mine"), ("moy/.config/moy/moy.toml", "# mine")]);
        home.write(&format!("{path}/inner"), "keep");
        if path == ".rc" {
            home.moy("c ~/.dotfiles");
        }
        let args = if path == ".rc" {
            "a abc"
        } else {
            "c ~/.dotfiles"
        };
        let ran = home.answer(args, "s\n");
        assert_eq!(ran.code, 2, "{}", ran.out);
        has(&ran, "already exists [b] back [s] skip");
        assert_eq!(home.read(&format!("{path}/inner")), "keep");

        assert_eq!(home.answer(args, "b\n").code, 0);
        assert!(home.is_link(path));
        assert_eq!(home.read(&format!("{path}.back/inner")), "keep");
    }
}

#[test]
fn a_folder_is_never_taken_as_moy_toml() {
    let home = Home::fresh(&[]);
    home.write(".config/moy/moy.toml/inner", "keep");
    let ran = home.answer("c ~/.dotfiles", "b\n");
    assert_eq!(ran.code, 0, "{}", ran.out);
    has(&ran, "already exists [b] back [s] skip");
    assert!(home.at(".dotfiles/moy/.config/moy/moy.toml").is_file());
    assert!(home.is_link(".config/moy/moy.toml"));
    assert_eq!(home.read(".config/moy/moy.toml.back/inner"), "keep");
}

#[test]
fn foreign_link() {
    let home = Home::with(&[("tmux/.tmux.conf", "mine")]);
    home.write("other/tmux.conf", "other");
    symlink("other/tmux.conf", home.at(".tmux.conf")).unwrap();
    has(
        &home.moy("s"),
        "tmux conflict ~/.tmux.conf -> ~/other/tmux.conf",
    );
    has(&home.moy("d tmux"), "moy did not link it");
    assert_eq!(home.read(".tmux.conf"), "other");
    assert_eq!(home.all("b\n").code, 0);
    assert_eq!(home.read(".tmux.conf"), "mine");
    assert_eq!(home.read("other/tmux.conf"), "other");
    assert!(home.is_link(".tmux.conf.back"));
}

#[test]
fn a_foreign_link_cannot_be_taken() {
    let home = Home::with(&[("tmux/.tmux.conf", "mine")]);
    home.write("other", "other");
    symlink("other", home.at(".tmux.conf")).unwrap();
    let ran = home.all("t\nd\n");
    has(&ran, "[b] back [s] skip");
    assert_eq!(ran.out.matches("type a letter above").count(), 2);
    assert_eq!(home.read(".dotfiles/tmux/.tmux.conf"), "mine");
}

#[test]
fn link_inside_the_dotfiles_folder() {
    let home = Home::with(&[("zsh/.zshrc", "z"), ("git/.gitconfig", "g")]);
    symlink("/tmp", home.at(".dotfiles/zsh/.odd")).unwrap();
    let ran = home.all("");
    assert_eq!(ran.code, 2);
    has(&ran, "~/.dotfiles/zsh/.odd is a link");
    assert!(!home.exists(".zshrc") && home.is_link(".gitconfig"));
    has(&home.moy("s"), "cannot attach zsh");
}

#[test]
fn keys_in_a_shared_folder_stay() {
    let home = Home::with(&[("ssh/.ssh/config", "mine")]);
    home.write(".ssh/id_ed25519", "key");
    assert_eq!(home.all("").code, 0);
    assert!(home.is_link(".ssh/config") && !home.is_link(".ssh"));
    assert_eq!(home.read(".ssh/id_ed25519"), "key");

    let home = Home::with(&[("ssh/.ssh/config", "mine")]);
    home.all("");
    let mode = fs::metadata(home.at(".ssh")).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
}

#[test]
fn never_works_through_a_link_into_the_dotfiles() {
    // As GNU Stow may leave it: the whole ~/.config is one link.
    let home = Home::fresh(&[
        ("nvim/.config/nvim/init.lua", "n"),
        ("git/.config/git/config", "g"),
    ]);
    symlink(".dotfiles/nvim/.config", home.at(".config")).unwrap();
    let ran = home.answer("c ~/.dotfiles", "b\nb\n");
    has(&ran, "~/.config is inside your dotfiles");
    assert!(!home.exists(".dotfiles/nvim/.config/moy"));

    // The same below a shared folder that is reached later.
    let home = Home::with(&[
        ("nvim/.local/share/nvim/x", "n"),
        ("git/.local/share/git/x", "g"),
    ]);
    symlink(".dotfiles/nvim/.local", home.at(".local")).unwrap();
    has(
        &home.moy("s"),
        "nvim detached ~/.local (old folder link, 1 file)",
    );
    home.all("b\nb\nb\nb\n");
    home.answer("d nvim", "u\nu\n");
    home.answer("d", "o\nu\nu\n");
    assert_eq!(home.read(".dotfiles/nvim/.local/share/nvim/x"), "n");
    assert!(!home.is_link(".dotfiles/nvim/.local/share/nvim"));
    assert!(!home.exists(".dotfiles/nvim/.local/share/git"));
}

#[test]
fn never_moves_the_dotfiles_folder_itself() {
    let home = Home::with(&[("odd/.dotfiles/x", "x")]);
    has(&home.all("b\n"), "~/.dotfiles is inside your dotfiles");
    assert_eq!(home.read(".dotfiles/odd/.dotfiles/x"), "x");
}

#[test]
fn skip_by_system() {
    let home = Home::with(&[
        ("i3/.i3", "i"),
        ("zsh/.zshrc", "z"),
        (
            "moy/.config/moy/moy.toml",
            "[skip]\nmacos = [\"i3\"]\nlinux = [\"i3\"]\n",
        ),
    ]);
    assert_eq!(home.all("").code, 0);
    assert!(!home.exists(".i3") && home.is_link(".zshrc"));
    assert!(!home.moy("s").out.contains("i3"));
    has(&home.moy("a i3"), "i3 is skipped");

    home.write(".dotfiles/moy/.config/moy/moy.toml", "[oops]");
    let ran = home.moy("a");
    assert_eq!(ran.code, 1);
    has(&ran, "moy.toml line 1");
}

// ------------------------------------------------------------------ take in

#[test]
fn takes_a_file_and_a_folder() {
    let home = Home::with(&[]);
    home.write(".zshrc", "z");
    home.write(".config/nvim/lua/a.lua", "a");
    fs::set_permissions(home.at(".zshrc"), fs::Permissions::from_mode(0o600)).unwrap();
    let ran = home.moy("a zsh ~/.zshrc");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert!(home.is_link(".zshrc") && !home.exists(".zshrc.back"));
    assert_eq!(home.read(".dotfiles/zsh/.zshrc"), "z");
    let meta = fs::metadata(home.at(".dotfiles/zsh/.zshrc")).unwrap();
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);

    // A path relative to the current folder works too. One level only: a
    // folder inside has to be named.
    let ran = home.answer("a nvim .config/nvim", "o\n");
    assert_eq!(ran.code, 1, "{}", ran.out);
    has(&ran, "skip lua/ (1 file)");
    has(
        &ran,
        "~/.config/nvim has only folders moy a nvim ~/.config/nvim/lua",
    );
    assert!(!home.exists(".dotfiles/nvim"));
    let ran = home.answer("a nvim .config/nvim/lua/", "o\n");
    assert_eq!(ran.code, 0, "{}", ran.out);
    has(
        &ran,
        "~/.config/nvim/lua here a.lua take 1 file into ~/.dotfiles/nvim/.config/nvim/lua? [o] okay [s] skip",
    );
    assert!(home.is_link(".config/nvim/lua/a.lua") && !home.is_link(".config/nvim"));
    assert_eq!(home.read(".dotfiles/nvim/.config/nvim/lua/a.lua"), "a");
    assert_eq!(home.moy("a nvim ~/.config/nvim").code, 0);
}

#[test]
fn take_in_when_both_exist_asks() {
    let home = Home::with(&[("zsh/.zshrc", "mine")]);
    home.write(".zshrc", "old");
    assert_eq!(home.answer("a zsh ~/.zshrc", "b\n").code, 0);
    assert_eq!(home.read(".zshrc"), "mine");
    assert_eq!(home.read(".zshrc.back"), "old");
}

#[test]
fn refuses_to_take() {
    let home = Home::with(&[("zsh/.zshrc", "z")]);
    home.write(".config/nvim/init.lua", "n");
    home.write(".ssh/id_rsa", "key");
    home.write(".gnupg/gpg.conf", "g");
    home.write(".has/file", "f");
    fs::create_dir(home.at(".only")).unwrap();
    symlink("file", home.at(".only/link")).unwrap();
    symlink("file", home.at(".link")).unwrap();
    let before = home.snapshot();
    for (args, why) in [
        ("a x ~/.config", "is shared choose a part of it"),
        ("a x ~/.ssh", "is shared choose a part of it"),
        ("a x ~/.gnupg", "is shared choose a part of it"),
        ("a x ~/.only", "has no files to take"),
        ("a x ~/.link", "is a link"),
        ("a x ~/.nothing", "does not exist"),
        ("a x /etc/hosts", "is not below ~"),
        ("a x ~", "~ is your home folder"),
        ("a x ~/.dotfiles", "dotfiles are inside"),
        ("a x ~/.dotfiles/zsh/.zshrc", ""),
        ("a .x ~/.has", "cannot be a package name"),
        ("a x/y ~/.has", "cannot be a package name"),
    ] {
        let ran = home.moy(args);
        assert_eq!(ran.code, 1, "{args}: {}", ran.out);
        has(&ran, why);
        assert_eq!(home.snapshot(), before, "{args}");
    }
}

#[test]
fn a_pipe_cannot_be_taken() {
    let home = Home::with(&[]);
    let made = Command::new("mkfifo").arg(home.at(".pipe")).status();
    assert!(made.unwrap().success());
    let ran = home.moy("a x ~/.pipe");
    assert_eq!(ran.code, 1, "{}", ran.out);
    has(&ran, "~/.pipe is not a plain file");
    assert!(!home.exists(".dotfiles/x"));
}

#[test]
fn takes_several_files() {
    let home = Home::with(&[]);
    for name in ["a", "b", "sub/c"] {
        home.write(&format!(".abc/{name}"), name);
    }
    let before = home.snapshot();
    let ran = home.moy("a abc ~/.abc/a ~/.abc/b --dry-run");
    has(&ran, "abc attach ~/.abc/a");
    has(&ran, "abc attach ~/.abc/b");
    assert_eq!(ran.out.matches("nothing changed yet").count(), 1);
    assert_eq!(home.snapshot(), before);

    // What fails does not stop the rest.
    let ran = home.moy("a abc ~/.abc/a ~/.abc/nope ~/.abc/b");
    assert_eq!(ran.code, 1, "{}", ran.out);
    has(&ran, "~/.abc/nope does not exist");
    assert!(home.is_link(".abc/a") && home.is_link(".abc/b"));
    // Again, and with a folder.
    let ran = home.answer("a abc ~/.abc/a ~/.abc/sub", "o\n");
    assert_eq!(ran.code, 0, "{}", ran.out);
    has(&ran, "abc attached ~/.abc/a");
    assert!(home.is_link(".abc/sub/c"));

    let ran = home.moy("d abc ~/.abc/a ~/.abc/b");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert!(!home.exists(".abc/a") && !home.exists(".abc/b"));
    assert!(home.is_link(".abc/sub/c"));

    // Before the first run it asks only once.
    let home = Home::fresh(&[]);
    home.write(".a", "a");
    home.write(".b", "b");
    let ran = home.answer("a abc ~/.a ~/.b", "s\ns\n");
    assert_eq!(ran.out.matches("config ~/.dotfiles?").count(), 1);
    assert_eq!(ran.code, 2);
    // An error before the question still counts.
    let ran = home.answer("a abc /etc/hosts ~/.a ~/.b", "s\ns\n");
    assert_eq!(ran.out.matches("config ~/.dotfiles?").count(), 1);
    assert_eq!(ran.code, 1);
    // Also if it cannot be done.
    fs::set_permissions(home.at(".dotfiles"), fs::Permissions::from_mode(0o500)).unwrap();
    let ran = home.answer("a abc ~/.a ~/.b", "o\no\n");
    fs::set_permissions(home.at(".dotfiles"), fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(ran.out.matches("config ~/.dotfiles?").count(), 1);
    has(&ran, "permission denied");
    // A path that is wrong in itself does not hide the question.
    let ran = home.answer("a abc /etc/hosts ~/.a", "o\n");
    assert_eq!(ran.code, 1);
    assert!(home.is_link(".a"), "{}", ran.out);
    // Without moy nothing more can be detached, and that is said.
    let ran = home.moy("d moy ~/.config/moy/moy.toml ~/.config/moy/other");
    assert_eq!(ran.code, 1);
    has(&ran, "no config found yet");
}

#[test]
fn a_backup_can_be_looked_at_before_undo() {
    let home = Home::with(&[("zsh/.zshrc", "size=1\n")]);
    home.write(".zshrc", "size=2\n");
    assert_eq!(home.answer("a zsh", "t\n").code, 0);
    // After take the backup is the old version of the package.
    let ran = home.answer("d zsh", "d\nu\n");
    assert_eq!(ran.code, 0, "{}", ran.out);
    has(&ran, "- dots ~/.dotfiles/zsh/.zshrc + back ~/.zshrc.back");
    has(&ran, "- 1 size=2 + 1 size=1");
    assert_eq!(home.read(".zshrc"), "size=1\n");

    let home = Home::with(&[("zsh/.zshrc", "z")]);
    assert_eq!(home.moy("a zsh").code, 0);
    home.write(".zshrc.back", "z");
    has(&home.answer("d zsh", "d\n"), "the files are equal");
    // A folder cannot be compared.
    fs::remove_file(home.at(".zshrc.back")).unwrap();
    assert_eq!(home.moy("a zsh").code, 0);
    home.write(".zshrc.back/x", "x");
    has(&home.moy("d zsh"), "~/.zshrc.back exists [u] undo [s] skip");
}

#[test]
fn takes_one_more_file() {
    let home = Home::with(&[("amm/.ammonite/a.sc", "a")]);
    home.all("");
    home.write(".ammonite/new.sc", "n");
    home.write(".ammonite/rt.jar", "junk");
    let ran = home.moy("a amm ~/.ammonite/new.sc");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert!(home.is_link(".ammonite/new.sc") && !home.is_link(".ammonite/rt.jar"));
    assert_eq!(home.read(".dotfiles/amm/.ammonite/new.sc"), "n");
    assert!(!home.exists(".dotfiles/amm/.ammonite/rt.jar"));
}

#[test]
fn takes_a_folder_without_what_must_stay() {
    let prepare = || {
        let home = Home::with(&[("amm/.ammonite/a.sc", "a")]);
        home.all("");
        ignore(&home, "amm/.ammonite", "cache/\n*.jar\n");
        home.write(".ammonite/b.sc", "b");
        home.write(".ammonite/rt.jar", "junk");
        home.write(".ammonite/cache/deep/x", "junk");
        home.write(".ammonite/.git/head", "h");
        symlink("/tmp", home.at(".ammonite/link")).unwrap();
        home
    };
    let home = prepare();
    let before = home.snapshot();
    for ran in [
        home.moy("a amm ~/.ammonite"),
        home.answer("a amm ~/.ammonite", "\n"),
    ] {
        assert_eq!(ran.code, 2, "{}", ran.out);
        assert_eq!(home.snapshot(), before);
    }
    let ran = home.moy("a amm ~/.ammonite --dry-run");
    has(
        &ran,
        "amm attach ~/.ammonite/b.sc stay .git (git data) link (link) rt.jar (in .moyignore) cache/ (in .moyignore) nothing changed yet",
    );
    assert_eq!(home.snapshot(), before);

    let ran = home.answer("a amm ~/.ammonite", "o\n");
    assert_eq!(ran.code, 0, "{}", ran.out);
    has(&ran, "~/.ammonite here b.sc stay");
    // The link made earlier is not worth a word.
    assert!(!ran.out.contains("a.sc (link)"), "{}", ran.out);
    assert!(home.is_link(".ammonite/b.sc"));
    assert_eq!(home.read(".ammonite/rt.jar"), "junk");
    for path in ["rt.jar", "cache", ".git", "link"] {
        assert!(
            !home.exists(&format!(".dotfiles/amm/.ammonite/{path}")),
            "{path}"
        );
    }
}

#[test]
fn takes_one_level_of_a_folder() {
    let home = Home::with(&[("abc/.abc/config", "c"), ("abc/.abc/themes/dark", "d")]);
    home.all("");
    home.write(".abc/new", "n");
    home.write(".abc/themes/light", "l");
    for i in 0..30 {
        home.write(&format!(".abc/cache/deep/{i}"), "junk");
    }
    let ran = home.answer("a abc ~/.abc", "o\n");
    assert_eq!(ran.code, 0, "{}", ran.out);
    has(
        &ran,
        "~/.abc here new skip cache/ (30 files) themes/ (1 file) take 1 file into ~/.dotfiles/abc/.abc?",
    );
    assert!(home.is_link(".abc/new") && !home.is_link(".abc/themes/light"));
    assert!(!home.exists(".dotfiles/abc/.abc/cache"));

    // Nothing new directly in it: nothing to ask, but the folders are named.
    let ran = home.moy("a abc ~/.abc");
    assert_eq!(ran.code, 0, "{}", ran.out);
    has(&ran, "skip cache/ (30 files) themes/ (1 file)");
    assert!(!ran.out.contains("take"), "{}", ran.out);

    assert_eq!(home.answer("a abc ~/.abc/themes", "o\n").code, 0);
    assert!(home.is_link(".abc/themes/light"));
}

#[test]
fn what_is_secret_is_up_to_the_user() {
    let home = Home::with(&[]);
    let key = "-----BEGIN OPENSSH PRIVATE KEY-----";
    home.write(".ssh/id_rsa", key);
    home.write(".ssh/work/config", "c");
    home.write(".ssh/work/id_rsa", key);
    home.write(".gnupg/gpg.conf", "g");
    for args in ["a ssh ~/.ssh/id_rsa", "a gpg ~/.gnupg/gpg.conf"] {
        let ran = home.moy(args);
        assert_eq!(ran.code, 0, "{args}: {}", ran.out);
    }
    assert!(home.is_link(".ssh/id_rsa") && home.is_link(".gnupg/gpg.conf"));
    assert_eq!(home.read(".dotfiles/ssh/.ssh/id_rsa"), key);
    let ran = home.answer("a ssh ~/.ssh/work", "o\n");
    assert_eq!(ran.code, 0, "{}", ran.out);
    has(&ran, "here config id_rsa take 2 files");
    assert!(home.is_link(".ssh/work/id_rsa"));
}

#[test]
fn gitignore_is_for_git_and_no_config() {
    let home = Home::with(&[
        ("zsh/.secrets", "s"),
        ("zsh/.config/zsh/.gitignore", "*\n"),
        ("zsh/.config/zsh/one", "1"),
        (".gitignore", "*\n"),
    ]);
    let done = Command::new("git")
        .args(["init", "-q"])
        .current_dir(home.at(".dotfiles"))
        .status()
        .unwrap();
    assert!(done.success());
    // Neither one in the home folder.
    home.write(".gitignore", "*\n");
    assert_eq!(home.all("").code, 0);
    assert!(home.is_link(".secrets") && home.is_link(".config/zsh/one"));
    assert!(!home.exists(".config/zsh/.gitignore"));
    home.write(".config/zsh/two", "2");
    let ran = home.moy("s");
    assert!(!ran.out.contains("gitignore"), "{}", ran.out);
    has(&ran, "found new in ~/.config/zsh: two");
    let before = home.snapshot();
    home.write(".config/zsh/.moyignore", "x");
    for file in [".gitignore", ".config/zsh/.moyignore"] {
        let ran = home.moy(&format!("a zsh ~/{file}"));
        assert_eq!(ran.code, 1, "{}", ran.out);
        has(&ran, "rules are no config");
    }
    fs::remove_file(home.at(".config/zsh/.moyignore")).unwrap();
    assert_eq!(home.snapshot(), before);
}

#[test]
fn moy_leaves_alone_what_is_in_moyignore() {
    // The dotfiles folder is no git repository here.
    let home = Home::with(&[
        ("amm/.ammonite/a.sc", "a"),
        ("amm/.ammonite/b.sc", "b"),
        ("amm/.ammonite/sub/c.sc", "c"),
        (
            "amm/.ammonite/.moyignore",
            "# mine\nb.sc\nSub/\nhistory\n*.jar\n",
        ),
    ]);
    home.write(".ammonite/history", "h");
    home.write(".ammonite/rt.jar", "j");
    home.write(".ammonite/b.sc", "not the same");
    let before = home.snapshot();
    let ran = home.moy("a --dry-run");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert_eq!(home.snapshot(), before);
    for args in ["a", "a amm"] {
        let ran = home.answer(args, "o\n");
        assert_eq!(ran.code, 0, "{args}: {}", ran.out);
        assert!(home.is_link(".ammonite/a.sc"));
        assert_eq!(home.read(".ammonite/b.sc"), "not the same");
        assert!(!home.exists(".ammonite/sub") && !home.exists(".ammonite/.moyignore"));
    }
    let ran = home.moy("s amm");
    assert_eq!(ran.out, "amm   attached   ~/.ammonite/a.sc\n");
    for path in ["b.sc", "rt.jar", "sub"] {
        let ran = home.answer(&format!("a amm ~/.ammonite/{path}"), "o\n");
        assert_eq!(ran.code, 1, "{path}: {}", ran.out);
        has(&ran, "is in .moyignore of amm");
    }
    has(&home.moy("a amm ~/.ammonite"), "attached ~/.ammonite/a.sc");
    assert_eq!(home.moy("d amm").code, 0);
    assert_eq!(home.read(".ammonite/b.sc"), "not the same");
}

#[test]
fn moyignore_needs_no_git() {
    let home = Home::with(&[("amm/.ammonite/a.sc", "a"), ("amm/.ammonite/b.jar", "b")]);
    home.write(".dotfiles/amm/.ammonite/.moyignore", "*\n!*.sc\n");
    home.write(".ammonite/cache/x.sc", "x");
    home.write(".ammonite/new.sc", "n");
    let ran = Command::new(env!("CARGO_BIN_EXE_moy"))
        .arg("s")
        .env("HOME", home.at(""))
        .env("PATH", home.at("no"))
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&ran.stdout);
    assert_eq!(ran.status.code(), Some(0), "{ran:?}");
    assert!(
        out.contains("~/.ammonite/a.sc") && !out.contains("b.jar"),
        "{out}"
    );
    assert!(out.contains("found new in ~/.ammonite: new.sc\n"), "{out}");
}

#[test]
fn rules_count_for_everything_below_and_the_nearest_wins() {
    let home = Home::with(&[
        ("x/.x/one.log", "1"),
        ("x/.x/keep/two.log", "2"),
        ("x/.x/keep/no", "n"),
        ("x/.x/:(top)a", "t"),
        ("x/.x/:b.log", "b"),
    ]);
    ignore(&home, "x", "*.log\n");
    ignore(&home, "x/.x/keep", "!*.log\nno\n");
    home.all("");
    assert!(!home.exists(".x/one.log") && home.is_link(".x/keep/two.log"));
    assert!(!home.exists(".x/keep/no"));
    assert!(home.is_link(".x/:(top)a") && !home.exists(".x/:b.log"));
}

#[test]
fn a_new_rule_never_removes_a_link() {
    let home = Home::with(&[("amm/.ammonite/a.sc", "a"), ("amm/.ammonite/b.sc", "b")]);
    home.all("");
    ignore(&home, "amm/.ammonite", "*\n");
    home.moy("a");
    has(&home.moy("s"), "amm attached ~/.ammonite/b.sc");
    assert!(home.is_link(".ammonite/b.sc"));
    // Detached, it stays detached.
    assert_eq!(home.moy("d amm ~/.ammonite/b.sc").code, 0);
    home.answer("a", "o\n");
    home.moy("a amm");
    assert!(!home.exists(".ammonite/b.sc") && home.is_link(".ammonite/a.sc"));
    assert!(!home.moy("s").out.contains("b.sc"));
    assert_eq!(home.read(".dotfiles/amm/.ammonite/b.sc"), "b");
    // Detach takes the ones that are still there.
    assert_eq!(home.moy("d amm").code, 0);
    assert!(!home.exists(".ammonite"));
}

#[test]
fn rules_cannot_hide_the_config_of_moy() {
    let home = Home::with(&[("zsh/.zshrc", "z")]);
    ignore(&home, "moy", "*\n");
    home.answer("d", "o\n");
    assert_eq!(home.moy("c ~/.dotfiles").code, 0);
    assert!(home.is_link(".config/moy/moy.toml"));
    has(&home.moy("s"), "moy attached ~/.config/moy/moy.toml");
}

#[test]
fn an_old_folder_link_opens_without_what_is_ignored() {
    let home = Home::with(&[("amm/.ammonite/a.sc", "a"), ("amm/.ammonite/history", "h")]);
    ignore(&home, "amm/.ammonite", "history\n");
    symlink(home.at(".dotfiles/amm/.ammonite"), home.at(".ammonite")).unwrap();
    let ran = home.moy("d amm ~/.ammonite/a.sc");
    assert_eq!(ran.code, 1, "{}", ran.out);
    has(&ran, "~/.ammonite is linked as a whole");
    assert_eq!(home.answer("a", "o\n").code, 0);
    assert!(!home.is_link(".ammonite") && home.is_link(".ammonite/a.sc"));
    assert!(!home.exists(".ammonite/history") && !home.exists(".ammonite/.moyignore"));
    assert_eq!(home.read(".dotfiles/amm/.ammonite/history"), "h");
}

// ------------------------------------------------------ names on the screen

/// No code reaches the terminal, and no name makes a line of its own.
fn safe(ran: &Ran) {
    let bad = |c: char| (c.is_control() && c != '\n') || matches!(c, '\u{202e}' | '\u{200f}');
    assert!(!ran.out.contains(bad), "{:?}", ran.out);
    assert!(
        !ran.out.lines().any(|l| l.starts_with("fake")),
        "{}",
        ran.out
    );
}

#[test]
fn a_name_cannot_change_the_output() {
    // An escape code, a line break, a code of one character, right to left.
    let names = [
        "a\u{1b}[2k",
        "b\nfake",
        "c\u{9b}2k\r",
        "d\u{202e}x",
        "e\u{200f}x",
    ];
    for name in names {
        let shown = name.escape_default().to_string();
        let file = format!(".{name}");
        let home = Home::with(&[(&format!("{name}/{file}"), "one")]);
        let check = |ran: Ran| {
            safe(&ran);
            has(&ran, &shown);
        };
        check(home.moy("s"));
        check(home.moy("a --dry-run"));
        // In the way: a link to a place with such a name, then a folder.
        symlink(home.at(&format!("far{name}")), home.at(&file)).unwrap();
        check(home.moy("s"));
        check(home.all("skip\n"));
        fs::remove_file(home.at(&file)).unwrap();
        home.write(&format!("{file}/{name}"), "two");
        check(home.all("skip\n"));
        fs::remove_dir_all(home.at(&file)).unwrap();
        check(home.all(""));
        assert!(home.is_link(&file));
        // A link in the package.
        symlink("x", home.at(&format!(".dotfiles/{name}/.{name}2"))).unwrap();
        check(home.moy("s"));
        // A folder to take.
        home.write(&format!(".far/{name}"), "x");
        check(home.answer("a far ~/.far", "skip\n"));
        check(home.answer("a far ~/.far", "okay\n"));
        check(home.answer("d", "okay\n"));
    }
}

#[test]
fn an_argument_cannot_change_the_output() {
    let home = Home::with(&[("abc/.abc", "one")]);
    let code = "x\u{1b}[2k";
    for args in [
        code.to_string(),
        format!("--{code}"),
        format!("s {code}"),
        format!("a {code}"),
        format!("a .{code}"),
        format!("a abc ~/{code}"),
        format!("a abc /{code}"),
        format!("d {code}"),
        format!("d abc ~/{code}"),
    ] {
        let ran = home.moy(&args);
        assert_eq!(ran.code, 1, "{args:?}");
        safe(&ran);
        has(&ran, "x\\u{1b}[2k");
    }
}

#[test]
fn usual_names_look_as_they_are() {
    // The last one has a joiner between two characters.
    let names = [
        ".\u{457}\u{436}\u{430}\u{43a}",
        ".\u{1f980}",
        ".a b\\n",
        ".\u{1f469}\u{200d}\u{1f4bb}",
    ];
    for name in names {
        let home = Home::with(&[(&format!("abc/{name}"), "one")]);
        has(&home.moy("s"), &format!("abc detached ~/{name}"));
    }
}

// ---------------------------------------------------- upper and lower case

/// macOS usually finds a file in any case. Then this is a home folder with
/// ~/.zshrc and ~/.config/abc/a, and with a package zsh.
fn any_case() -> Option<Home> {
    let home = Home::with(&[("zsh/.zprofile", "p")]);
    home.write(".zshrc", "z");
    home.write(".config/abc/a", "one");
    home.exists(".ZSHRC").then_some(home)
}

/// The names in a folder as they are on the disk.
fn names(folder: PathBuf) -> Vec<String> {
    let all = fs::read_dir(folder).unwrap();
    let mut all: Vec<String> = all
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    all.sort();
    all
}

#[test]
fn a_file_keeps_the_name_it_has_on_the_disk() {
    let Some(home) = any_case() else { return };
    let ran = home.moy("a zsh ~/.ZSHRC");
    assert_eq!(ran.code, 0, "{}", ran.out);
    has(&ran, "zsh attached ~/.zshrc");
    assert!(names(home.at("")).contains(&".zshrc".into()));
    assert_eq!(names(home.at(".dotfiles/zsh")), [".zprofile", ".zshrc"]);

    // The folders above too, and a folder that is moved in.
    let ran = home.moy("a abc ~/.CONFIG/Abc/A");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert_eq!(names(home.at(".dotfiles/abc")), [".config"]);
    assert_eq!(names(home.at(".dotfiles/abc/.config")), ["abc"]);
    assert_eq!(names(home.at(".dotfiles/abc/.config/abc")), ["a"]);
    home.write(".config/abc/b", "two");
    let ran = home.answer("a abc ~/.config/ABC", "okay\n");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert_eq!(names(home.at(".dotfiles/abc/.config/abc")), ["a", "b"]);
}

#[test]
fn a_shared_folder_is_known_in_any_case() {
    let Some(home) = any_case() else { return };
    let ran = home.moy("a abc ~/.CONFIG");
    assert_eq!(ran.code, 1);
    has(&ran, "~/.config is shared choose a part of it");

    // Not with `home.moy`: these messages have names in capital letters.
    let refused = |package: &str, path: &str| {
        let ran = Command::new(env!("CARGO_BIN_EXE_moy"))
            .args(["a", package, path])
            .env("HOME", home.at(""))
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&ran.stdout) + String::from_utf8_lossy(&ran.stderr);
        assert!(
            text.contains("is shared\nchoose a part of it"),
            "{path}: {text}"
        );
        assert_eq!(ran.status.code(), Some(1), "{path}: {text}");
    };
    // Only the package has it, like on a new computer.
    home.write(".dotfiles/ssh/.ssh/config", "x");
    refused("ssh", &home.at(".SSH").display().to_string());
    assert!(!home.exists(".ssh"));
    // The disk itself has it in an unusual case.
    home.write(".GNUPG/a", "x");
    refused("abc", &home.at(".gnupg").display().to_string());
    refused("abc", &home.at(".GNUPG").display().to_string());
    assert!(!home.is_link(".GNUPG/a"));
}

#[test]
fn a_file_of_a_package_is_found_in_any_case() {
    let Some(home) = any_case() else { return };
    assert_eq!(home.moy("a zsh ~/.ZPROFILE").code, 0);
    assert!(names(home.at("")).contains(&".zprofile".into()));
    let ran = home.moy("d zsh ~/.Zprofile");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert!(!home.exists(".zprofile"));
}

#[test]
fn the_home_folder_is_known_in_any_case() {
    let Some(home) = any_case() else { return };
    let typed = home.at(".zshrc").display().to_string().to_uppercase();
    let ran = home.moy(&format!("a zsh {typed}"));
    assert_eq!(ran.code, 0, "{}", ran.out);
    has(&ran, "zsh attached ~/.zshrc");
    assert_eq!(names(home.at(".dotfiles/zsh")), [".zprofile", ".zshrc"]);
}

/// One letter, written as one character or as two. macOS takes both for the
/// same name.
#[test]
fn a_letter_with_two_forms_keeps_the_one_on_the_disk() {
    let (one, two) = ("\u{439}", "\u{438}\u{306}");
    let home = Home::with(&[]);
    home.write(&format!(".{one}"), "x");
    if !home.exists(&format!(".{two}")) {
        return;
    }
    let ran = home.moy(&format!("a abc ~/.{two}"));
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert_eq!(names(home.at(".dotfiles/abc")), [format!(".{one}")]);
}

#[test]
fn a_package_is_found_in_any_case() {
    let Some(home) = any_case() else { return };
    let ran = home.moy("a ZSH ~/.zshrc");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert!(names(home.at(".dotfiles")).contains(&"zsh".into()));
    let to = fs::read_link(home.at(".zshrc")).unwrap();
    assert_eq!(to, home.at(".dotfiles/zsh/.zshrc"));
    assert_eq!(home.moy("a Zsh").code, 0);
    let ran = home.moy("d ZSH");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert!(!home.exists(".zshrc"));
}

// ------------------------------------------------- folders linked as a whole

#[test]
fn a_folder_link_becomes_a_folder() {
    // As moy 0.1.0 and GNU Stow leave it: absolute and relative links.
    let prepare = || {
        let home = Home::fresh(&[
            ("nvim/.config/nvim/init.lua", "n"),
            ("nvim/.config/nvim/lua/a.lua", "a"),
            ("amm/.ammonite/a.sc", "a"),
            ("moy/.config/moy/moy.toml", ""),
        ]);
        fs::create_dir(home.at(".config")).unwrap();
        for (path, to) in [
            (".config/moy", "moy/.config/moy"),
            (".config/nvim", "nvim/.config/nvim"),
        ] {
            symlink(home.at(".dotfiles").join(to), home.at(path)).unwrap();
        }
        symlink(".dotfiles/amm/.ammonite", home.at(".ammonite")).unwrap();
        home
    };

    let home = prepare();
    let before = home.snapshot();
    has(&home.moy(""), "folder: ~/.dotfiles");
    let ran = home.moy("s");
    assert_eq!(ran.code, 0, "{}", ran.out);
    has(&ran, "amm detached ~/.ammonite (old folder link, 1 file)");
    has(
        &home.moy("a --dry-run"),
        "nvim attach ~/.config/nvim/lua/a.lua",
    );
    assert_eq!(home.snapshot(), before);

    let ran = home.all("");
    assert_eq!(ran.code, 0, "{}", ran.out);
    for path in [
        ".config/moy",
        ".config/nvim",
        ".config/nvim/lua",
        ".ammonite",
    ] {
        assert!(!home.is_link(path) && home.exists(path), "{path}");
    }
    for path in [
        ".config/moy/moy.toml",
        ".config/nvim/init.lua",
        ".config/nvim/lua/a.lua",
        ".ammonite/a.sc",
    ] {
        assert!(home.is_link(path), "{path}");
        assert!(!home.is_link(&format!(".dotfiles/{path}")));
    }
    home.write(".ammonite/rt.jar", "junk");
    assert!(!home.exists(".dotfiles/amm/.ammonite/rt.jar"));
    let before = home.snapshot();
    assert_eq!(home.moy("a").code, 0);
    assert_eq!(home.snapshot(), before);

    // Detach without attach before it: the folder link goes, its backup is offered.
    let home = prepare();
    home.write(".ammonite.back/a.sc", "old");
    let ran = home.answer("d amm", "u\n");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert_eq!(home.read(".ammonite/a.sc"), "old");
    assert_eq!(home.answer("d", "o\n").code, 0);
    assert!(!home.exists(".config/nvim") && !home.exists(".config/moy"));
    assert_eq!(home.read(".dotfiles/nvim/.config/nvim/init.lua"), "n");
}

#[test]
fn a_folder_link_survives_a_failure() {
    let home = Home::with(&[("app/.config/app/x", "x")]);
    symlink(home.at(".dotfiles/app/.config/app"), home.at(".config/app")).unwrap();
    let lock =
        |mode| fs::set_permissions(home.at(".config"), fs::Permissions::from_mode(mode)).unwrap();
    lock(0o555);
    if fs::write(home.at(".config/probe"), "").is_ok() {
        return lock(0o755);
    }
    let before = home.snapshot();
    let ran = home.answer("a app", "u\n");
    let same = home.snapshot() == before;
    lock(0o755);
    assert_eq!(ran.code, 1, "{}", ran.out);
    has(&ran, "could not open the folder link ~/.config/app");
    assert!(same);
}

#[test]
fn never_works_through_a_foreign_folder_link() {
    let home = Home::with(&[("nvim/.config/nvim/init.lua", "mine")]);
    home.write("other/nvim/init.lua", "other");
    symlink(home.at("other/nvim"), home.at(".config/nvim")).unwrap();
    let ran = home.all("b\n");
    assert_eq!(ran.code, 2, "{}", ran.out);
    has(
        &ran,
        "conflict ~/.config/nvim/init.lua (~/.config/nvim is a link to ~/other/nvim)",
    );
    assert_eq!(home.read("other/nvim/init.lua"), "other");
    assert!(!home.is_link("other/nvim/init.lua"));
}

#[test]
fn never_takes_through_a_foreign_folder_link() {
    let home = Home::with(&[]);
    home.write("other/nvim/init.lua", "other");
    home.write("other/nvim/lua/a.lua", "a");
    home.write(".ssh/id_rsa", "key");
    symlink(home.at("other/nvim"), home.at(".config/nvim")).unwrap();
    symlink(home.at(".ssh"), home.at("keys")).unwrap();
    let before = home.snapshot();
    for (args, why) in [
        ("a nvim ~/.config/nvim/init.lua", "~/.config/nvim is a link"),
        ("a nvim ~/.config/nvim/lua", "~/.config/nvim is a link"),
        ("a nvim ~/.config/nvim", "is a link to ~/other/nvim"),
        ("a x ~/keys/id_rsa", "~/keys is a link to ~/.ssh"),
        ("a x ~/keys", "is a link to ~/.ssh"),
    ] {
        let ran = home.answer(args, "o\n");
        assert_eq!(home.snapshot(), before, "{args}");
        assert_eq!(ran.code, 1, "{args}: {}", ran.out);
        has(&ran, why);
    }

    // The same for moy's own folder.
    let home = Home::fresh(&[]);
    home.write("other/moy/moy.toml", "# mine");
    fs::create_dir(home.at(".config")).unwrap();
    symlink(home.at("other/moy"), home.at(".config/moy")).unwrap();
    home.answer("c ~/.dotfiles", "b\n");
    assert!(!home.is_link("other/moy/moy.toml"));
    assert_eq!(home.read("other/moy/moy.toml"), "# mine");
}

#[test]
fn a_folder_link_behind_a_foreign_link_stays() {
    let home = Home::with(&[("p/.foo/bar/f", "f")]);
    fs::create_dir(home.at("other")).unwrap();
    symlink(home.at(".dotfiles/p/.foo/bar"), home.at("other/bar")).unwrap();
    symlink(home.at("other"), home.at(".foo")).unwrap();
    let before = home.snapshot();
    let ran = home.moy("a p");
    assert_eq!(ran.code, 2, "{}", ran.out);
    has(&ran, "~/.foo is a link to ~/other");
    assert_eq!(home.snapshot(), before);
}

#[test]
fn a_folder_link_in_the_way_of_another_package() {
    let home = Home::with(&[("aaa/.config/app/a", "a"), ("bbb/.config/app/b", "b")]);
    symlink(home.at(".dotfiles/aaa/.config/app"), home.at(".config/app")).unwrap();
    // The dry run says the same as the real one.
    let ran = home.moy("a --dry-run");
    assert_eq!(ran.code, 0, "{}", ran.out);
    has(
        &ran,
        "aaa attach ~/.config/app/a bbb attach ~/.config/app/b nothing changed yet",
    );
    let ran = home.all("");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert!(home.is_link(".config/app/a") && home.is_link(".config/app/b"));
    assert!(!home.exists(".dotfiles/aaa/.config/app/b"));
}

#[test]
fn a_moy_toml_that_lost_its_link() {
    // Some editors save by replacing the file.
    let home = Home::with(&[("zsh/.zshrc", "z")]);
    fs::remove_file(home.at(".config/moy/moy.toml")).unwrap();
    home.write(".config/moy/moy.toml", "# edited");
    has(&home.moy("s"), "no config found yet");
    let ran = home.answer("c ~/.dotfiles", "b\n");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert_eq!(home.read(".config/moy/moy.toml.back"), "# edited");
    has(&home.moy(""), "folder: ~/.dotfiles");
}

// ------------------------------------------------------------------- detach

#[test]
fn detach_removes_only_empty_folders() {
    let home = Home::with(&[("abc/.abc/one/two", "2"), ("ssh/.ssh/keys/list", "l")]);
    home.all("");
    let mode = fs::metadata(home.at(".ssh")).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    home.write(".abc/own", "o");
    assert_eq!(home.moy("d abc").code, 0);
    assert!(!home.exists(".abc/one") && home.exists(".abc/own"));
    // A folder of many programs stays.
    assert_eq!(home.moy("d ssh").code, 0);
    assert!(!home.exists(".ssh/keys") && home.exists(".ssh"));
}

#[test]
fn detach_and_restore() {
    let home = Home::with(&[("zsh/.zshrc", "mine")]);
    home.write(".zshrc", "old");
    home.all("b\n");

    // Enter keeps the backup where it is.
    let ran = home.answer("d zsh", "\n");
    assert_eq!(ran.code, 0);
    has(&ran, "~/.zshrc.back exists [d] diff [u] undo [s] skip");
    assert!(!home.exists(".zshrc") && home.exists(".zshrc.back"));
    assert_eq!(home.read(".dotfiles/zsh/.zshrc"), "mine");

    // It is still offered later.
    assert_eq!(home.answer("d zsh", "u\n").code, 0);
    assert_eq!(home.read(".zshrc"), "old");
    assert!(!home.exists(".zshrc.back"));

    // A real file is never removed.
    has(&home.moy("d zsh"), "moy did not link it");
    assert_eq!(home.read(".zshrc"), "old");
}

#[test]
fn detach_everything() {
    let home = Home::with(&[("zsh/.zshrc", "z"), ("nvim/.config/nvim/init.lua", "n")]);
    home.all("");
    let before = home.snapshot();

    // Nobody to ask, Enter and skip do nothing.
    for ran in [
        home.moy("d"),
        home.answer("d", "\n"),
        home.answer("d", "s\n"),
    ] {
        assert_eq!(ran.code, 2);
        assert_eq!(home.snapshot(), before);
    }
    let ran = home.answer("d", "okay\n");
    assert_eq!(ran.code, 0, "{}", ran.out);
    has(
        &ran,
        "detach all and moy? your files are safe moy will start anew [o] okay [s] skip",
    );
    for path in [
        ".zshrc",
        ".config/nvim",
        ".config/moy",
        ".config/nvim/init.lua",
    ] {
        assert!(!home.exists(path), "{path}");
    }
    assert_eq!(home.read(".dotfiles/nvim/.config/nvim/init.lua"), "n");
    has(&home.moy(""), "folder: not set yet");
}

// --------------------------------------------------------------- dead links

/// Two files in ~/.config/abc, attached.
fn two_attached() -> Home {
    let home = Home::with(&[("abc/.config/abc/a", "one"), ("abc/.config/abc/b", "two")]);
    assert_eq!(home.all("").code, 0);
    home
}

#[test]
fn a_deleted_file_leaves_no_dead_link() {
    let home = two_attached();
    fs::remove_file(home.at(".dotfiles/abc/.config/abc/a")).unwrap();
    let ran = home.moy("s");
    has(
        &ran,
        "abc orphaned ~/.config/abc/a\nabc attached ~/.config/abc/b",
    );
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert!(!ran.out.contains("found new"), "{}", ran.out);

    let before = home.snapshot();
    has(&home.moy("a --dry-run"), "abc detach ~/.config/abc/a");
    assert_eq!(before, home.snapshot());
    // Without okay nothing happens.
    assert_eq!(home.answer("a", "skip\n").code, 2);
    assert_eq!(before, home.snapshot());

    assert_eq!(home.all("").code, 0);
    assert!(!home.exists(".config/abc/a"));
    assert!(home.is_link(".config/abc/b"));
    assert!(!home.moy("s").out.contains("orphaned"));
}

#[test]
fn a_renamed_file_gets_a_new_link() {
    let home = two_attached();
    let at = |name: &str| home.at(&format!(".dotfiles/abc/.config/abc/{name}"));
    fs::rename(at("a"), at("c")).unwrap();
    let ran = home.moy("s");
    has(&ran, "abc orphaned ~/.config/abc/a");
    has(&ran, "abc detached ~/.config/abc/c");
    let ran = home.moy("a abc");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert!(!home.exists(".config/abc/a"));
    assert_eq!(home.read(".config/abc/c"), "one");
}

#[test]
fn a_renamed_package_needs_no_question() {
    let home = two_attached();
    fs::rename(home.at(".dotfiles/abc"), home.at(".dotfiles/xyz")).unwrap();
    let ran = home.moy("s");
    has(&ran, "xyz orphaned ~/.config/abc/a");
    assert!(!ran.out.contains("conflict"), "{}", ran.out);
    has(&home.moy("a --dry-run"), "xyz attach ~/.config/abc/a");
    let ran = home.moy("a xyz");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert_eq!(home.read(".config/abc/a"), "one");
    has(&home.moy("s"), "xyz attached ~/.config/abc/a");
}

/// The same with one link for the whole folder, by moy 0.1.0 or GNU Stow.
#[test]
fn a_renamed_package_with_an_old_folder_link() {
    let home = Home::with(&[("xyz/.abc/a", "one"), ("xyz/.abc/b", "two")]);
    symlink(home.at(".dotfiles/abc/.abc"), home.at(".abc")).unwrap();
    let ran = home.moy("s");
    has(&ran, "xyz detached ~/.abc (old folder link, 2 files)");
    assert_eq!(ran.code, 0, "{}", ran.out);
    let ran = home.all("");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert!(!home.is_link(".abc"));
    assert_eq!(home.read(".abc/a"), "one");

    // Or detach it: only the link goes.
    let home = Home::with(&[("xyz/.abc/a", "one")]);
    symlink(home.at(".dotfiles/abc/.abc"), home.at(".abc")).unwrap();
    assert_eq!(home.moy("d xyz").code, 0);
    assert!(!home.exists(".abc"));
    assert_eq!(home.read(".dotfiles/xyz/.abc/a"), "one");
}

#[test]
fn an_empty_folder_of_a_package_hides_no_dead_link() {
    let home = Home::with(&[("xyz/.other", "x")]);
    fs::create_dir(home.at(".dotfiles/xyz/.abc")).unwrap();
    symlink(home.at(".dotfiles/abc/.abc"), home.at(".abc")).unwrap();
    has(&home.moy("s"), "abc orphaned ~/.abc");
    assert_eq!(home.all("").code, 0);
    assert!(!home.exists(".abc"));
}

#[test]
fn attach_removes_dead_links_of_what_it_does_not_attach() {
    // Another package has the file now, but ignores it or is skipped.
    let toml = "[skip]\nmacos = [\"xyz\"]\nlinux = [\"xyz\"]\n";
    for (file, text) in [
        ("xyz/.moyignore", ".abc"),
        ("moy/.config/moy/moy.toml", toml),
    ] {
        let home = Home::with(&[("abc/.abc", "one"), ("abc/.other", "x")]);
        assert_eq!(home.all("").code, 0);
        fs::remove_file(home.at(".dotfiles/abc/.abc")).unwrap();
        home.write(".dotfiles/xyz/.abc", "two");
        home.write(&format!(".dotfiles/{file}"), text);
        has(&home.moy("s"), "xyz orphaned ~/.abc");
        has(&home.moy("a --dry-run"), "xyz detach ~/.abc");
        let ran = home.all("");
        assert_eq!(ran.code, 0, "{}", ran.out);
        assert!(!home.exists(".abc"), "{file}");
        assert!(!home.moy("s").out.contains("orphaned"));
    }
}

#[test]
fn attach_removes_a_dead_folder_link_of_what_it_does_not_attach() {
    let toml = "[skip]\nmacos = [\"xyz\", \"two\"]\nlinux = [\"xyz\", \"two\"]\n";
    for (file, text) in [
        ("xyz/.moyignore", ".abc/"),
        ("moy/.config/moy/moy.toml", toml),
    ] {
        let home = Home::with(&[("xyz/.abc/a", "one"), ("xyz/.abc/b", "two")]);
        home.write(&format!(".dotfiles/{file}"), text);
        if file.starts_with("moy") {
            home.write(".dotfiles/two/.abc/c", "three");
        }
        symlink(home.at(".dotfiles/abc/.abc"), home.at(".abc")).unwrap();
        let ran = home.moy("a --dry-run");
        assert_eq!(
            ran.out.matches("detach   ~/.abc\n").count(),
            1,
            "{}",
            ran.out
        );
        let ran = home.all("");
        assert_eq!(ran.code, 0, "{}", ran.out);
        assert!(!home.exists(".abc"), "{file}: {}", ran.out);
    }

    // Some files are wanted: they get their links.
    let home = Home::with(&[("xyz/.abc/a", "one"), ("xyz/.abc/b", "two")]);
    home.write(".dotfiles/xyz/.moyignore", ".abc/a");
    symlink(home.at(".dotfiles/abc/.abc"), home.at(".abc")).unwrap();
    assert_eq!(home.moy("a xyz").code, 0);
    assert!(!home.exists(".abc/a"));
    assert!(home.is_link(".abc/b"));
}

#[test]
fn a_dead_folder_link_that_another_package_opens() {
    let toml = "[skip]\nmacos = [\"xyz\"]\nlinux = [\"xyz\"]\n";
    for (file, text) in [
        ("xyz/.moyignore", ".abc/a"),
        ("moy/.config/moy/moy.toml", toml),
    ] {
        let home = Home::with(&[("two/.abc/b", "two"), ("xyz/.abc/a", "one")]);
        home.write(&format!(".dotfiles/{file}"), text);
        symlink(home.at(".dotfiles/abc/.abc"), home.at(".abc")).unwrap();
        let ran = home.all("back\n");
        assert_eq!(ran.code, 0, "{}", ran.out);
        assert!(home.is_link(".abc/b"), "{}", ran.out);
        assert!(!home.exists(".abc/a"), "{}", ran.out);
        assert!(!home.exists(".abc.back"), "{}", ran.out);
    }
}

/// The text of the link names a path that is gone, but the system follows the
/// link on the way and finds a file.
#[test]
fn a_link_that_only_looks_dead_stays() {
    let home = Home::with(&[("abc/.other", "x")]);
    home.write("far/x", "one");
    fs::create_dir(home.at("far/d")).unwrap();
    symlink(home.at("far/d"), home.at(".dotfiles/abc/d")).unwrap();
    symlink(home.at(".dotfiles/abc/d/../x"), home.at("x")).unwrap();
    assert_eq!(home.read("x"), "one");
    assert!(!home.moy("s").out.contains("orphaned"));
    home.answer("d", "okay\n");
    assert_eq!(home.read("x"), "one");
}

#[test]
fn one_dead_folder_link_of_two_packages_is_detached_once() {
    let home = Home::with(&[("xyz/.abc/a", "one"), ("two/.abc/b", "two")]);
    symlink(home.at(".dotfiles/abc/.abc"), home.at(".abc")).unwrap();
    let ran = home.moy("d --dry-run");
    assert_eq!(ran.out.matches("~/.abc").count(), 1, "{}", ran.out);
    assert_eq!(home.answer("d", "okay\n").code, 0);
    assert!(!home.exists(".abc"));
}

/// Links made by hand that only look like the ones of moy.
#[test]
fn a_link_that_only_looks_like_ours() {
    // A folder of the package is a link.
    let home = Home::with(&[("abc/.other", "x")]);
    home.write("far/a", "one");
    symlink(home.at("far"), home.at(".dotfiles/abc/.abc")).unwrap();
    fs::create_dir(home.at(".abc")).unwrap();
    symlink(home.at(".dotfiles/abc/.abc/a"), home.at(".abc/a")).unwrap();
    has(&home.moy("d abc ~/.abc/a"), "moy did not link it");
    assert!(home.is_link(".abc/a"));

    // The link is inside the dotfiles folder.
    let home = Home::with(&[("abc/.dotfiles/xyz/a", "one"), ("xyz/.other", "x")]);
    let link = home.at(".dotfiles/xyz/a");
    symlink(home.at(".dotfiles/abc/.dotfiles/xyz/a"), &link).unwrap();
    home.moy("d abc ~/.dotfiles/xyz/a");
    assert!(link.is_symlink());
}

#[test]
fn a_deleted_package_with_files_in_the_home_folder() {
    let home = Home::with(&[("zsh/.zshrc", "z"), ("abc/.abc", "a")]);
    assert_eq!(home.all("").code, 0);
    fs::remove_dir_all(home.at(".dotfiles/zsh")).unwrap();
    has(&home.moy("s"), "zsh orphaned ~/.zshrc");
    let ran = home.moy("d zsh");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert!(!home.exists(".zshrc"));
    assert_eq!(home.moy("d zsh").code, 1);
}

#[test]
fn only_the_folders_of_the_packages_are_searched() {
    let home = Home::with(&[("abc/.config/abc/a", "one"), ("zsh/.zshrc", "z")]);
    assert_eq!(home.all("").code, 0);
    fs::remove_dir_all(home.at(".dotfiles/abc")).unwrap();
    // A known limit: no package has ~/.config/abc any more.
    assert!(!home.moy("s").out.contains("orphaned"));
    assert!(home.is_link(".config/abc/a"));
}

#[test]
fn detach_removes_dead_links_and_empty_folders() {
    let home = two_attached();
    fs::remove_file(home.at(".dotfiles/abc/.config/abc/a")).unwrap();
    has(&home.moy("d --dry-run"), "abc detach ~/.config/abc/a");
    let ran = home.answer("d", "okay\n");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert!(!home.exists(".config/abc"));

    let home = two_attached();
    fs::remove_file(home.at(".dotfiles/abc/.config/abc/a")).unwrap();
    let ran = home.moy("d abc ~/.config/abc/a");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert!(!home.exists(".config/abc/a"));
    assert!(home.is_link(".config/abc/b"));
}

#[test]
fn a_dead_link_with_a_backup_can_be_undone() {
    let home = Home::with(&[("abc/.abc", "new"), ("abc/.other", "x")]);
    home.write(".abc", "old");
    assert_eq!(home.all("back\n").code, 0);
    fs::remove_file(home.at(".dotfiles/abc/.abc")).unwrap();
    assert_eq!(home.answer("d abc", "undo\n").code, 0);
    assert_eq!(home.read(".abc"), "old");
}

#[test]
fn a_relative_dead_link_of_stow() {
    let home = Home::with(&[("cli/.other", "x")]);
    symlink(".dotfiles/cli/.colors", home.at(".colors")).unwrap();
    has(&home.moy("s"), "cli orphaned ~/.colors");
    assert_eq!(home.all("").code, 0);
    assert!(!home.exists(".colors"));
}

/// The dotfiles folder is now at `~/dots`, and moy knows it.
fn moved(home: &Home) {
    fs::rename(home.at(".dotfiles"), home.at("dots")).unwrap();
    let ran = home.moy("c ~/dots");
    assert_eq!(ran.code, 0, "{}", ran.out);
}

#[test]
fn a_moved_dotfiles_folder_gets_new_links() {
    let home = two_attached();
    home.write(".dotfiles/old/.old/x", "x");
    home.write(".dotfiles/stow/.stow/y", "y");
    home.write(".dotfiles/stow/.stowrc", "rc");
    // By moy 0.1.0, and by GNU Stow.
    symlink(home.at(".dotfiles/old/.old"), home.at(".old")).unwrap();
    symlink(".dotfiles/stow/.stow", home.at(".stow")).unwrap();
    symlink(".dotfiles/stow/.stowrc", home.at(".stowrc")).unwrap();
    moved(&home);

    let ran = home.moy("s");
    has(&ran, "abc orphaned ~/.config/abc/a");
    has(&ran, "old detached ~/.old (old folder link, 1 file)");
    has(&ran, "stow orphaned ~/.stowrc");
    assert_eq!(ran.code, 0, "{}", ran.out);
    let before = home.snapshot();
    has(&home.moy("a --dry-run"), "abc attach ~/.config/abc/a");
    assert_eq!(before, home.snapshot());

    let ran = home.all("");
    assert_eq!(ran.code, 0, "{}", ran.out);
    for (path, text) in [(".old/x", "x"), (".stow/y", "y"), (".stowrc", "rc")] {
        assert!(home.is_link(path), "{path}");
        assert_eq!(home.read(path), text);
    }
    assert_eq!(home.read(".config/abc/a"), "one");
    let ran = home.moy("s");
    assert!(!ran.out.contains("orphaned"), "{}", ran.out);
    assert!(!ran.out.contains("detached"), "{}", ran.out);
}

#[test]
fn what_was_attached_stays_attached_after_a_move() {
    let home = Home::with(&[
        ("abc/.abc/a", "a"),
        ("abc/.abc/b", "b"),
        ("i3/.i3", "i"),
        ("old/.old/x", "x"),
    ]);
    symlink(home.at(".dotfiles/old/.old"), home.at(".old")).unwrap();
    for name in ["abc", "i3"] {
        assert_eq!(home.moy(&format!("a {name}")).code, 0);
    }
    // Neither a new rule nor `[skip]` removes a link, so a move does not either.
    ignore(&home, "abc/.abc", "a\n");
    let skip = "[skip]\nmacos = [\"i3\", \"old\"]\nlinux = [\"i3\", \"old\"]\n";
    home.write(".dotfiles/moy/.config/moy/moy.toml", skip);
    moved(&home);
    let ran = home.moy("a --dry-run");
    assert!(!ran.out.contains("detach"), "{}", ran.out);
    let ran = home.all("");
    assert_eq!(ran.code, 0, "{}", ran.out);
    for (path, text) in [
        (".abc/a", "a"),
        (".abc/b", "b"),
        (".i3", "i"),
        (".old/x", "x"),
    ] {
        assert_eq!(home.read(path), text);
        assert!(home.is_link(path), "{path}");
    }
}

#[test]
fn a_moved_folder_link_keeps_its_ignored_files() {
    let cases = ["cache\n", "*\n"].map(|rules| [(rules, "a"), (rules, "a old ~/.old")]);
    for (rules, command) in cases.into_iter().flatten() {
        let home = Home::with(&[
            ("old/.old/x", "x"),
            ("old/.old/cache", "c"),
            ("old/.old/.gitignore", "g"),
        ]);
        ignore(&home, "old/.old", rules);
        symlink(home.at(".dotfiles/old/.old"), home.at(".old")).unwrap();
        moved(&home);
        let ran = match command {
            "a" => home.all(""),
            named => home.moy(named),
        };
        assert_eq!(ran.code, 0, "{}", ran.out);
        assert!(!home.is_link(".old"), "{}", ran.out);
        assert!(ran.out.contains("~/.old/cache"), "{}", ran.out);
        assert_eq!(home.read(".old/x"), "x");
        assert_eq!(home.read(".old/cache"), "c");
        assert!(!home.exists(".old/.moyignore") && !home.exists(".old/.gitignore"));
        assert!(!home.moy("a").out.contains("attach all"));
    }
}

#[test]
fn a_disk_that_is_not_there_is_not_gone() {
    let home = Home::with(&[("zsh/.zshrc", "z")]);
    let away = "/Volumes/moy-test-no-such-disk/dots/zsh/.zshrc";
    symlink(away, home.at(".zshrc")).unwrap();
    // Not with `Home::run`: this path has a capital letter.
    let mut command = Command::new(env!("CARGO_BIN_EXE_moy"));
    let done = command.arg("s").env("HOME", &home.0).output().unwrap();
    let out = String::from_utf8_lossy(&done.stdout);
    let row = format!("zsh   conflict   ~/.zshrc -> {away}");
    assert!(out.contains(&row), "{out}");
}

#[test]
fn links_of_a_moved_dotfiles_folder_can_be_detached() {
    let home = two_attached();
    moved(&home);
    assert_eq!(home.answer("d", "okay\n").code, 0);
    assert!(!home.exists(".config/abc"));
    assert_eq!(home.read("dots/abc/.config/abc/a"), "one");
}

#[test]
fn a_link_into_a_folder_that_only_looks_like_the_old_one() {
    let home = Home::with(&[("abc/.abc", "one"), ("zsh/.zshrc", "two")]);
    // The other folder is still there, only without this file.
    fs::create_dir(home.at("other")).unwrap();
    symlink(home.at("other/abc/.abc"), home.at(".abc")).unwrap();
    // The folder is gone, but this was the file of another package.
    symlink(home.at("gone/bash/.zshrc"), home.at(".zshrc")).unwrap();
    let ran = home.moy("s");
    has(&ran, "abc conflict ~/.abc -> ~/other/abc/.abc");
    has(&ran, "zsh conflict ~/.zshrc -> ~/gone/bash/.zshrc");
    let before = home.snapshot();
    home.all("s\ns\n");
    assert_eq!(before, home.snapshot());
}

#[test]
fn dead_links_that_are_not_ours_stay() {
    let home = Home::with(&[("abc/.config/abc/a", "one")]);
    assert_eq!(home.all("").code, 0);
    let root = home.at(".dotfiles");
    // Somewhere else, and a link by hand to another path of the dotfiles.
    symlink(home.at("nowhere"), home.at(".config/abc/far")).unwrap();
    symlink(root.join("abc/other"), home.at(".config/abc/hand")).unwrap();
    symlink(root.join("gone"), home.at(".gone")).unwrap();
    let before = home.snapshot();
    assert!(!home.moy("s").out.contains("orphaned"));
    assert_eq!(home.all("").code, 0);
    assert_eq!(before, home.snapshot());
    assert_eq!(home.answer("d", "okay\n").code, 0);
    assert!(home.is_link(".config/abc/far"));
    assert!(home.is_link(".config/abc/hand"));
    assert!(home.is_link(".gone"));
}

#[test]
fn never_searches_behind_a_foreign_folder_link() {
    let home = Home::with(&[("abc/.abc/a", "one"), ("abc/.other", "x")]);
    let dead = home.at(".dotfiles/abc/.abc/b");
    fs::create_dir(home.at("far")).unwrap();
    symlink(dead, home.at("far/b")).unwrap();
    symlink(home.at("far"), home.at(".abc")).unwrap();
    assert!(!home.moy("s").out.contains("orphaned"));
    home.all("");
    assert!(home.is_link("far/b"));
}

#[test]
fn a_folder_that_cannot_be_read_is_not_gone() {
    let home = two_attached();
    let folder = home.at(".dotfiles/abc/.config/abc");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o000)).unwrap();
    let ran = home.answer("a", "okay\n");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(!ran.out.contains("orphaned"), "{}", ran.out);
    assert!(home.is_link(".config/abc/a"));
}

// ------------------------------------------------------------------- status

#[test]
fn status_rows_and_filter() {
    let home = Home::with(&[
        ("zsh/.zshrc", "z"),
        ("zsh/.zshenv", "e"),
        ("git/.gitconfig", "g"),
    ]);
    home.write(".gitconfig", "old");
    symlink(home.at(".dotfiles/zsh/.zshrc"), home.at(".zshrc")).unwrap();
    let before = home.snapshot();
    let ran = home.moy("s");
    assert_eq!(ran.code, 2);
    let expected = [
        "git   conflict   ~/.gitconfig",
        "zsh   detached   ~/.zshenv",
        "zsh   attached   ~/.zshrc",
        "moy   attached   ~/.config/moy/moy.toml",
    ];
    assert_eq!(ran.out.lines().collect::<Vec<_>>(), expected);
    let ran = home.moy("status zsh");
    assert_eq!(ran.code, 0);
    assert!(!ran.out.contains("git"));
    has(&home.moy("s gitconf"), "git conflict");
    assert_eq!(home.moy("s nothing").code, 1);
    assert_eq!(home.snapshot(), before);
}

#[test]
fn status_tells_what_is_new() {
    let home = Home::with(&[
        ("abc/.abc/config", "c"),
        ("abc/.abc/themes/dark", "d"),
        ("app/.config/app/one", "1"),
        ("two/.config/app/two", "2"),
        ("zsh/.zshrc", "z"),
    ]);
    home.write(".zshrc", "old");
    home.all("b\n");
    let quiet = |ran: &Ran| assert!(!ran.out.contains("found new"), "{}", ran.out);

    // Not in home, not in ~/.config, no backups, no empty folders, no links.
    home.write(".other", "o");
    home.write(".config/other/x", "o");
    home.write(".abc/config.back", "b");
    fs::create_dir(home.at(".abc/empty")).unwrap();
    symlink("/tmp", home.at(".abc/link")).unwrap();
    quiet(&home.moy("s"));

    home.write(".abc/new", "n");
    home.write(".abc/themes/light", "l");
    home.write(".abc/themes/blue", "b");
    home.write(".abc/cache/junk", "j");
    home.write(".config/app/more/x", "x");
    let before = home.snapshot();
    let ran = home.moy("s");
    assert_eq!(ran.code, 0, "{}", ran.out);
    let end = "\n\nfound new in ~/.abc: new, cache/\n\
               found new in ~/.abc/themes: blue, light\n\
               found new in ~/.config/app: more/\n";
    assert!(ran.out.ends_with(end), "{}", ran.out);
    has(&home.moy("s abc"), "found new in ~/.abc: new, cache/");
    assert!(!home.moy("s abc").out.contains("app"));
    quiet(&home.moy("s zsh"));
    quiet(&home.moy("a"));
    quiet(&home.moy("a abc"));
    assert_eq!(home.snapshot(), before);

    // Not more than three names.
    home.write(".abc/themes/red", "r");
    has(&home.moy("s"), "in ~/.abc/themes: blue, light, red found");
    home.write(".abc/themes/pink", "p");
    home.write(".abc/themes/zinc", "z");
    has(
        &home.moy("s"),
        "in ~/.abc/themes: blue, light, pink, 2 more",
    );
    for name in ["red", "pink", "zinc"] {
        fs::remove_file(home.at(&format!(".abc/themes/{name}"))).unwrap();
    }

    // What is in .moyignore is no news.
    ignore(&home, "abc/.abc", "cache/\n/new\n");
    let ran = home.moy("s");
    assert!(!ran.out.contains("in ~/.abc:"), "{}", ran.out);
    has(&ran, "found new in ~/.abc/themes: blue, light");
}

/// Write the rules for this folder of a package.
fn ignore(home: &Home, folder: &str, rules: &str) {
    home.write(&format!(".dotfiles/{folder}/.moyignore"), rules);
}

#[test]
fn news_only_next_to_files_of_the_package() {
    let user = ".local/share/code/user";
    let home = Home::with(&[(&format!("code/{user}/settings.json"), "s")]);
    home.all("");
    home.write(".local/share/code/cache/x", "x");
    home.write(".local/share/code/state", "x");
    let ran = home.moy("s");
    assert!(!ran.out.contains("found new"), "{}", ran.out);
    home.write(&format!("{user}/keys.json"), "k");
    let end = format!("\n\nfound new in ~/{user}: keys.json\n");
    let ran = home.moy("s");
    assert!(ran.out.ends_with(&end), "{}", ran.out);
}

#[test]
fn a_folder_with_nothing_to_take_is_no_news() {
    let home = Home::with(&[("abc/.abc/config", "c")]);
    home.all("");
    ignore(&home, "abc/.abc", "*.log\n");
    home.write(".abc/finder/.DS_Store", "f");
    home.write(".abc/logs/deep/a.log", "l");
    home.write(".abc/old/a.back", "b");
    fs::create_dir_all(home.at(".abc/empty/deep")).unwrap();
    fs::create_dir(home.at(".abc/links")).unwrap();
    symlink("/tmp", home.at(".abc/links/tmp")).unwrap();
    let ran = home.moy("s");
    assert!(!ran.out.contains("found new"), "{}", ran.out);
    // One good file is enough, also behind an ignored one.
    home.write(".abc/logs/deep/b", "b");
    has(&home.moy("s"), "found new in ~/.abc: logs/");
}

#[test]
fn a_file_that_a_rule_takes_back_is_news() {
    let home = Home::with(&[("abc/.abc/config", "c")]);
    home.all("");
    home.write(".abc/sub/a.log", "a");
    home.write(".abc/sub/b.toml", "b");
    for rules in ["*\n!*/\n!*.toml\n", "/sub/*\n!/sub/b.toml\n"] {
        ignore(&home, "abc/.abc", rules);
        has(&home.moy("a abc ~/.abc --dry-run"), "skip sub/ (1 file)");
        has(&home.moy("s"), "found new in ~/.abc: sub/");
    }
    ignore(&home, "abc/.abc", "sub/\n");
    let ran = home.moy("s");
    assert!(!ran.out.contains("found new"), "{}", ran.out);
}

#[test]
fn a_backup_folder_is_no_news() {
    let home = Home::with(&[("abc/.abc/config", "c")]);
    home.all("");
    home.write(".abc/themes.back/dark", "d");
    home.write(".abc/plug/old.back.2/x", "x");
    let ran = home.moy("s");
    assert!(!ran.out.contains("found new"), "{}", ran.out);
}

#[test]
fn ignore_rules_of_all_packages_in_a_folder_count() {
    let home = Home::with(&[("app/.config/app/one", "1"), ("two/.config/app/two", "2")]);
    home.all("");
    ignore(&home, "two/.config/app", "/junk\n/cache/\n");
    home.write(".config/app/junk", "j");
    home.write(".config/app/cache/x", "x");
    for command in ["s", "s app", "s two"] {
        let ran = home.moy(command);
        assert!(!ran.out.contains("found new"), "{command}: {}", ran.out);
    }
}

#[test]
fn naming_an_old_folder_link_leaves_out_what_is_ignored() {
    for path in ["~/.ammonite", "~/.ammonite/sub"] {
        let home = Home::with(&[
            ("amm/.ammonite/a.sc", "a"),
            ("amm/.ammonite/history", "h"),
            ("amm/.ammonite/sub/b.sc", "b"),
            ("amm/.ammonite/sub/history", "h"),
        ]);
        ignore(&home, "amm/.ammonite", "history\n");
        symlink(home.at(".dotfiles/amm/.ammonite"), home.at(".ammonite")).unwrap();
        let ran = home.moy(&format!("a amm {path} --dry-run"));
        assert!(!ran.out.contains("history"), "{path}: {}", ran.out);
        let ran = home.answer(&format!("a amm {path}"), "o\n");
        assert_eq!(ran.code, 0, "{path}: {}", ran.out);
        assert!(home.is_link(".ammonite/sub/b.sc") && !home.is_link(".ammonite"));
        assert!(!home.exists(".ammonite/history") && !home.exists(".ammonite/sub/history"));
    }
}

#[test]
fn an_old_link_of_gitignore_can_be_detached() {
    let prepare = || {
        let home = Home::with(&[("git/.gitignore", "*.log\n"), ("git/.gitconfig", "g")]);
        home.all("");
        assert!(!home.exists(".gitignore"));
        // As 0.1.0 made it.
        symlink(home.at(".dotfiles/git/.gitignore"), home.at(".gitignore")).unwrap();
        home
    };
    for (args, answers) in [("d git", ""), ("d", "o\n")] {
        let home = prepare();
        has(&home.moy("s"), "git attached ~/.gitignore");
        let ran = home.answer(args, answers);
        assert_eq!(ran.code, 0, "{args}: {}", ran.out);
        assert!(!home.is_link(".gitignore"), "{args}");
        assert_eq!(home.read(".dotfiles/git/.gitignore"), "*.log\n");
    }
}

#[test]
fn detaches_one_file() {
    let home = Home::with(&[("zsh/.zshrc", "mine"), ("zsh/.config/zsh/one", "1")]);
    home.write(".zshrc", "old");
    home.write(".other", "o");
    home.all("b\n");
    let before = home.snapshot();
    has(
        &home.moy("d zsh ~/.config/zsh/one --dry-run"),
        "zsh detach ~/.config/zsh/one nothing changed yet",
    );
    for (args, why) in [
        ("d zsh ~/.other", "~/.other is not in the package zsh"),
        ("d zsh ~", "is not in the package"),
        ("d zsh /etc/hosts", "/etc/hosts is not in the package"),
        ("d zsh ~/.config/zsh", "is a folder choose a file of it"),
        ("d nope ~/.zshrc", "no package nope"),
    ] {
        let ran = home.moy(args);
        assert_eq!(ran.code, 1, "{args}: {}", ran.out);
        has(&ran, why);
    }
    assert_eq!(home.snapshot(), before);

    let ran = home.moy("d zsh ~/.config/zsh/one");
    assert_eq!(ran.out, "zsh   detached   ~/.config/zsh/one\n");
    assert!(!home.exists(".config/zsh") && home.exists(".config"));
    assert!(home.is_link(".zshrc"));
    assert_eq!(home.read(".dotfiles/zsh/.config/zsh/one"), "1");
    let ran = home.answer("d zsh ~/.zshrc", "u\n");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert_eq!(home.read(".zshrc"), "old");
    // Not a link of moy.
    assert_eq!(home.moy("d zsh ~/.zshrc").code, 2);
    assert_eq!(home.read(".zshrc"), "old");
    has(
        &home.moy("d moy ~/.config/moy/moy.toml"),
        "moy will start anew",
    );
}

#[test]
fn the_first_column_fits_what_is_shown() {
    let home = Home::with(&[("abc/.abc", "a"), ("starship/.starship", "s")]);
    assert_eq!(home.moy("s abc").out, "abc   detached   ~/.abc\n");
    has(&home.moy("s"), "abc detached ~/.abc");
    assert!(
        home.moy("s")
            .out
            .starts_with("abc        detached   ~/.abc\n")
    );
    home.moy("a starship");
    let ran = home.moy("a --dry-run");
    assert!(
        ran.out.starts_with("abc   attach   ~/.abc\n"),
        "{}",
        ran.out
    );
    let ran = home.moy("d --dry-run");
    assert!(ran.out.starts_with("starship   detach"), "{}", ran.out);
}

#[test]
fn identical_is_not_a_conflict() {
    let home = Home::with(&[
        ("abc/.abc/x", "same"),
        ("abc/.abc/sub/y", "same"),
        ("zsh/.zshrc", "same"),
    ]);
    home.write(".abc/x", "same");
    home.write(".abc/sub/y", "same");
    home.write(".zshrc", "same");
    let before = home.snapshot();

    // Status and dry run agree: there is nothing to decide.
    let ran = home.moy("s");
    assert_eq!(ran.code, 0, "{}", ran.out);
    has(
        &ran,
        "abc detached ~/.abc/sub/y abc detached ~/.abc/x zsh detached ~/.zshrc",
    );
    let ran = home.moy("a --dry-run");
    assert_eq!(ran.code, 0, "{}", ran.out);
    has(
        &ran,
        "abc attach ~/.abc/sub/y abc attach ~/.abc/x zsh attach ~/.zshrc",
    );
    let ran = home.answer("a", "s\n");
    has(
        &ran,
        "abc detached ~/.abc/sub/y abc detached ~/.abc/x zsh detached ~/.zshrc",
    );

    // Detach lists only what is attached or in conflict.
    let ran = home.answer("d", "s\n");
    assert!(!ran.out.contains("~/.abc") && !ran.out.contains("~/.zshrc"));
    let ran = home.moy("d zsh");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert_eq!(ran.out.trim(), "zsh   detached   ~/.zshrc");
    assert_eq!(home.snapshot(), before);

    // Any difference is a conflict again.
    home.write(".zshrc", "diff");
    home.write(".abc/sub/y", "more");
    let ran = home.moy("s");
    assert_eq!(ran.code, 2, "{}", ran.out);
    has(
        &ran,
        "abc conflict ~/.abc/sub/y abc detached ~/.abc/x zsh conflict ~/.zshrc",
    );
}

// ----------------------------------------------------------------- dry run

#[test]
fn dry_run_changes_nothing() {
    let home = Home::with(&[
        ("zsh/.zshrc", "z"),
        ("git/.gitconfig", "g"),
        ("abc/.abc/x", "x"),
        ("tmux/.tmux.conf", "t"),
    ]);
    home.write(".gitconfig", "old");
    home.write(".abc/x", "x");
    home.write(".abc/y", "y");
    home.write(".vimrc", "v");
    symlink("other", home.at(".tmux.conf")).unwrap();
    let before = home.snapshot();
    let ran = home.answer("a --dry-run", "o\nb\nb\n");
    let expected = [
        "abc    attach   ~/.abc/x",
        "git    choose   ~/.gitconfig",
        "                diff / take / back / skip",
        "tmux   choose   ~/.tmux.conf -> ~/other",
        "                back / skip",
        "zsh    attach   ~/.zshrc",
        "",
        "nothing changed yet",
    ];
    assert_eq!(ran.out.lines().collect::<Vec<_>>(), expected);
    has(
        &home.moy("--dry-run a vim ~/.vimrc"),
        "vim attach ~/.vimrc take into ~/.dotfiles/vim/.vimrc nothing changed yet",
    );
    home.moy("s --dry-run");
    assert_eq!(home.snapshot(), before);

    home.all("b\nb\n");
    let before = home.snapshot();
    let ran = home.answer("d --dry-run", "o\nu\nu\n");
    has(
        &ran,
        "git detach ~/.gitconfig git choose ~/.gitconfig.back diff / undo / skip",
    );
    has(
        &ran,
        "moy detach ~/.config/moy/moy.toml nothing changed yet",
    );
    assert_eq!(home.snapshot(), before);

    // Before the first run it only points to moy c.
    let home = Home::fresh(&[("zsh/.zshrc", "z")]);
    let before = home.snapshot();
    has(&home.answer("a --dry-run", "o\no\n"), "start: moy c");
    has(
        &home.moy("c ~/.dotfiles --dry-run"),
        "moy attach ~/.config/moy",
    );
    has(&home.moy("c ~/new --dry-run"), "make ~/new");
    assert_eq!(home.snapshot(), before);
}

// ------------------------------------------------------------------ failure

#[test]
fn failure_reports_and_leaves_everything() {
    let home = Home::with(&[("app/.config/app/x", "mine")]);
    home.write(".config/app/x", "old");
    let lock = |mode| {
        fs::set_permissions(home.at(".config/app"), fs::Permissions::from_mode(mode)).unwrap()
    };
    lock(0o555);
    // Root ignores rights, then there is nothing to test.
    if fs::write(home.at(".config/app/probe"), "").is_ok() {
        lock(0o755);
        return;
    }
    let before = home.snapshot();
    let ran = home.answer("a app", "b\nr\nu\n");
    let same = home.snapshot() == before;
    lock(0o755);
    assert_eq!(ran.code, 1, "{}", ran.out);
    assert_eq!(
        ran.out.matches("could not attach ~/.config/app/x").count(),
        2
    );
    has(&ran, "~/.config/app/.moy-probe");
    has(&ran, "[r] redo [u] undo");
    assert!(same);
    assert_eq!(home.answer("a app", "b\n").code, 0);
}

#[test]
fn a_folder_that_cannot_be_read_stops_only_its_package() {
    let home = Home::with(&[("abc/.abc/x", "x"), ("zsh/.zshrc", "z")]);
    assert_eq!(home.all("").code, 0);
    let set = |mode| {
        let folder = home.at(".dotfiles/abc/.abc");
        fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
    };
    set(0o000);
    // Root ignores rights, then there is nothing to test.
    if fs::read_dir(home.at(".dotfiles/abc/.abc")).is_ok() {
        return;
    }
    let ran = home.moy("s");
    has(
        &ran,
        "cannot attach abc ~/.dotfiles/abc/.abc: permission denied",
    );
    assert!(!ran.out.contains("os error"), "{}", ran.out);
    has(&ran, "zsh attached ~/.zshrc");
    assert_eq!(ran.code, 2);
    fs::remove_file(home.at(".zshrc")).unwrap();
    let ran = home.all("");
    has(&ran, "zsh attached ~/.zshrc");
    assert_eq!(ran.code, 2);
    assert_eq!(home.moy("a abc").code, 1);

    // moy stays too, so that the rest can be detached later.
    let ran = home.answer("d", "okay\n");
    has(
        &ran,
        "cannot detach abc ~/.dotfiles/abc/.abc: permission denied",
    );
    has(&ran, "detach all but moy? your files are safe [o] okay");
    assert_eq!(ran.code, 2);
    assert!(!home.exists(".zshrc") && home.is_link(".abc/x"));
    set(0o755);
    let ran = home.answer("d", "okay\n");
    has(&ran, "detach all and moy?");
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert!(!home.exists(".abc") && !home.exists(".config/moy"));
}

#[test]
fn help_comes_also_when_the_first_run_is_not_finished() {
    let home = Home::fresh(&[("moy/.config/moy/moy.toml", "# mine\n")]);
    home.write(".config/moy/moy.toml", "# other\n");
    let ran = home.answer("", "o\ns\n");
    has(&ran, "~/.config/moy/moy.toml already exists");
    has(&ran, "folder: not set yet moy a [name] attach");
    assert_eq!(ran.code, 2);
    // The other commands say why they stop, with the same code.
    let ran = home.answer("s", "o\ns\n");
    has(&ran, "no config found yet start: moy c [path]");
    assert_eq!(ran.code, 2);
    let ran = home.answer("", "o\nb\n");
    assert!(ran.out.contains("\n\nstable: moy @"), "{}", ran.out);
    assert_eq!(ran.code, 0);
}

#[test]
fn what_the_first_run_leaves_alone_counts_in_every_command() {
    for args in [
        "",
        "s zsh",
        "a zsh",
        "a zsh ~/.zshrc",
        "a zsh ~/.zshrc ~/.zshenv",
    ] {
        let home = Home::fresh(&[("moy/.abc", "a"), ("zsh/.zshrc", "z"), ("zsh/.zshenv", "e")]);
        home.write(".abc", "other");
        let ran = home.answer(args, "o\ns\n");
        has(&ran, "~/.abc already exists");
        assert_eq!(ran.code, 2, "{args}: {}", ran.out);
        assert!(home.is_link(".config/moy/moy.toml"));
        assert_eq!(home.is_link(".zshrc"), args.starts_with('a'), "{args}");
        assert_eq!(
            home.is_link(".zshenv"),
            args.contains("env") || args == "a zsh"
        );
        assert_eq!(home.read(".abc"), "other");
    }
}

#[test]
fn detach_does_not_hide_a_link_in_the_package() {
    let home = Home::with(&[("zsh/.zshrc", "z")]);
    assert_eq!(home.moy("a zsh").code, 0);
    let source = home.at(".dotfiles/zsh/.zshrc");
    fs::remove_file(&source).unwrap();
    symlink("/etc/hosts", &source).unwrap();
    let ran = home.moy("d zsh");
    has(&ran, "~/.dotfiles/zsh/.zshrc is a link");
    assert_eq!(ran.code, 2);
    let ran = home.answer("d", "okay\n");
    has(&ran, "cannot detach zsh ~/.dotfiles/zsh/.zshrc is a link");
    has(&ran, "detach all but moy?");
    assert_eq!(ran.code, 2);
    assert!(home.is_link(".config/moy/moy.toml"));
    // By name moy goes in any case, and says so.
    symlink("/etc/hosts", home.at(".dotfiles/moy/.other")).unwrap();
    let ran = home.moy("d moy");
    has(&ran, "moy will start anew");
    assert_eq!(ran.code, 2);
}

#[test]
fn a_skipped_package_with_a_link_keeps_moy() {
    let home = Home::with(&[("abc/.abc", "a"), ("zsh/.zshrc", "z")]);
    assert_eq!(home.all("").code, 0);
    let source = home.at(".dotfiles/abc/.abc");
    fs::remove_file(&source).unwrap();
    symlink("/etc/hosts", &source).unwrap();
    let skip = "[skip]\nmacos = [\"abc\"]\nlinux = [\"abc\"]\n";
    home.write(".dotfiles/moy/.config/moy/moy.toml", skip);
    // It is skipped, but its old link may still be there, as here.
    let ran = home.answer("d", "okay\n");
    has(&ran, "cannot detach abc ~/.dotfiles/abc/.abc is a link");
    has(&ran, "detach all but moy?");
    assert_eq!(ran.code, 2);
    assert!(home.is_link(".abc") && !home.exists(".zshrc"));
    assert!(home.is_link(".config/moy/moy.toml"));
}

#[test]
fn a_failed_first_run_is_an_error() {
    let home = Home::fresh(&[]);
    fs::create_dir_all(home.at(".config/moy")).unwrap();
    let set = |mode| {
        let folder = home.at(".config/moy");
        fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
    };
    set(0o500);
    // Root ignores rights, then there is nothing to test.
    if fs::write(home.at(".config/moy/try"), "").is_ok() {
        return;
    }
    let ran = home.answer("", "o\nu\n");
    set(0o755);
    has(&ran, "could not attach ~/.config/moy/moy.toml");
    has(&ran, "folder: not set yet moy a [name] attach");
    assert_eq!(ran.code, 1);
}

#[test]
fn status_finds_names_in_any_case() {
    let home = Home::with(&[("zsh/.zshrc", "z"), ("abc/.Abc", "a")]);
    has(&home.moy("s ZSH"), "zsh detached ~/.zshrc");
    has(&home.moy("s zShRc"), "zsh detached ~/.zshrc");
    assert_eq!(home.moy("s nope").code, 1);
}

#[test]
fn a_package_with_nothing_to_do_says_so() {
    let home = Home::with(&[("abc/.moyignore", "x\n"), ("abc/x", "x")]);
    fs::create_dir(home.at(".dotfiles/empty")).unwrap();
    for name in ["abc", "empty"] {
        let ran = home.moy(&format!("a {name}"));
        assert_eq!((ran.code, ran.out.trim()), (0, "nothing to link now"));
        let ran = home.moy(&format!("d {name}"));
        assert_eq!((ran.code, ran.out.trim()), (0, "nothing is attached"));
    }
}

#[test]
fn wrong_use() {
    let home = Home::with(&[]);
    for args in [
        "x",
        "a --force",
        "a b c d",
        "s a b",
        "d a b",
        "c a b",
        "--version",
        "a -n",
    ] {
        assert_eq!(home.moy(args).code, 1, "{args}");
    }
    has(&home.moy("s"), "there is no package moy a [name] [path]");
    has(&home.moy("a"), "there is no package moy a [name] [path]");
}

// ----------------------------------------------------------- random actions

/// Random numbers, always the same ones for one seed.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as usize % n
    }

    fn one<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.below(from.len())]
    }
}

const NAMES: &[&str] = &["one", "two"];
const FILES: &[&str] = &[
    ".rc",
    ".ssh/config",
    ".config/app/a",
    ".config/app/b",
    ".config/app/sub/c",
];
const PLACES: &[&str] = &[
    ".rc",
    ".ssh/config",
    ".config/app",
    ".config/app/a",
    ".config/app/b",
    ".config/app/sub",
    ".config/app/sub/c",
];

/// What a person or another program does. Whatever is not possible right now
/// just does not happen.
fn live(home: &Home, dice: &mut Dice, step: usize) -> String {
    let file = dice.one(FILES);
    let ours = format!(".dotfiles/{}/{file}", dice.one(NAMES));
    let text = format!("text {step}");
    let write = |path: &str, text: &str| {
        let path = home.at(path);
        let _ = fs::create_dir_all(path.parent().unwrap());
        let _ = fs::write(path, text);
    };
    let link = |to: PathBuf, path: &str| {
        let path = home.at(path);
        let _ = fs::create_dir_all(path.parent().unwrap());
        let _ = symlink(to, path);
    };
    match dice.below(9) {
        0 | 1 => {
            write(file, &text);
            format!("write {file}")
        }
        2 => {
            write(&ours, &text);
            format!("write {ours}")
        }
        3 => {
            write(file, &text);
            write(&ours, &text);
            format!("write {file} and {ours}")
        }
        4 => {
            // Many programs save like this, and a link is gone then.
            let _ = fs::remove_file(home.at(file));
            write(file, &text);
            format!("replace {file}")
        }
        5 => {
            // Of a file that is attached, if it is one: the link is dead then.
            let ours = fs::read_link(home.at(file)).unwrap_or(home.at(&ours));
            let _ = fs::remove_file(&ours);
            format!("remove {}", ours.display())
        }
        6 => {
            write("other", &text);
            link(home.at("other"), file);
            format!("link {file} to another file")
        }
        7 => {
            let folder = ".config/app";
            let ours = format!(".dotfiles/{}/{folder}", dice.one(NAMES));
            // Like moy 0.1.0 and GNU Stow.
            if home.at(&ours).is_dir() && !home.is_link(folder) {
                let _ = fs::remove_dir_all(home.at(folder));
                link(home.at(&ours), folder);
            }
            format!("link {folder} as a whole to {ours}")
        }
        _ => {
            let rules = format!(".dotfiles/{}/.moyignore", dice.one(NAMES));
            write(
                &rules,
                &format!("{}\n# {text}", dice.one(&["", "b", "sub/"])),
            );
            format!("write {rules}")
        }
    }
}

/// Is it in .moyignore, and only there because the folder is linked as a whole?
/// When moy opens that link, this file gets no link of its own.
fn is_left_out(home: &Home, file: &str) -> bool {
    let Ok(package) = fs::read_link(home.at(".config/app")) else {
        return false;
    };
    let rules = package.join("../../.moyignore");
    let rules = fs::read_to_string(rules).unwrap_or_default();
    let rule = rules.lines().next().unwrap_or_default();
    file.starts_with(".config/app/") && !rule.is_empty() && file.contains(&format!("/{rule}"))
}

/// The content of every file, wherever it is. Links are not followed.
fn texts(dir: &Path, all: &mut std::collections::BTreeSet<String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let meta = fs::symlink_metadata(&path).unwrap();
        if meta.is_dir() {
            texts(&path, all);
        } else if meta.is_file() {
            all.insert(fs::read_to_string(&path).unwrap());
        }
    }
}

/// `MOY_RUNS=1000 MOY_START=7` tries more, and others.
#[test]
fn random_actions_lose_no_file() {
    let number = |name, default| std::env::var(name).map_or(default, |n| n.parse().unwrap());
    let start: u64 = number("MOY_START", 1);
    for seed in start..start + number("MOY_RUNS", 20) {
        random_actions(seed);
    }
}

fn random_actions(seed: u64) {
    // Also when moy panics, and there is no story. Only shown on a failure.
    eprintln!("MOY_START={seed} MOY_RUNS=1");
    let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let home = Home::with(&[("one/.rc", "one"), ("two/.config/app/a", "two")]);
    let mut log = Vec::new();
    for step in 0..40 {
        if dice.below(2) == 0 {
            log.push(live(&home, &mut dice, step));
            continue;
        }
        let name = dice.one(NAMES);
        let place = home.at(dice.one(PLACES));
        let place = place.display();
        let other = home.at(dice.one(PLACES));
        let other = other.display();
        let mut args = match dice.below(11) {
            0 | 1 => "a".into(),
            2 => format!("a {name}"),
            3..=5 => format!("a {name} {place}"),
            6 => "d".into(),
            7 => format!("d {name}"),
            8 => format!("a {name} {place} {other}"),
            9 => format!("d {name} {place} {other}"),
            _ => format!("d {name} {place}"),
        };
        let mut looks = false;
        match dice.below(10) {
            // The first run asks to configure moy, and then does it.
            0 => (args, looks) = ("s".into(), home.is_link(".config/moy/moy.toml")),
            1 => (args, looks) = (args + " --dry-run", true),
            _ => {}
        }
        let words = [
            "okay", "okay", "okay", "back", "take", "take", "diff", "diff", "undo", "redo", "skip",
        ];
        let answers: Vec<&str> = (0..8).map(|_| dice.one(&words)).collect();
        // Sometimes a folder is closed, so that a step on the way fails.
        let closed = ["", ".config/app", ".ssh", ".dotfiles/one", ".dotfiles/two"];
        let closed = home.at(dice.one(&closed));
        let close = dice.below(4) == 0 && closed.is_dir() && !closed.is_symlink();
        let rights = fs::metadata(&closed).map(|meta| meta.permissions());

        let (mut before, mut after) = Default::default();
        texts(&home.0, &mut before);
        let all = looks.then(|| home.snapshot());
        let found = |file: &&&str| fs::read(home.at(file)).is_ok();
        let there = FILES.iter().filter(found);
        let there: Vec<_> = there.filter(|file| !is_left_out(&home, file)).collect();
        if close {
            fs::set_permissions(&closed, fs::Permissions::from_mode(0o500)).unwrap();
        }
        let ran = home.answer(&args, &(answers.join("\n") + "\n"));
        if close {
            fs::set_permissions(&closed, rights.unwrap()).unwrap();
        }
        texts(&home.0, &mut after);

        let shut = if close {
            format!(" ({} is closed)", closed.display())
        } else {
            String::new()
        };
        log.push(format!(
            "moy {args}{shut}: {}\n{}",
            answers.join(" "),
            ran.out
        ));
        let lost: Vec<_> = before.difference(&after).collect();
        let story = || format!("MOY_START={seed} MOY_RUNS=1\n{}", log.join("\n"));
        assert!(lost.is_empty(), "lost {lost:?}, {}", story());
        assert!((0..3).contains(&ran.code), "code {}, {}", ran.code, story());
        if args.starts_with('a') {
            // A program still finds its config, now or as before.
            let gone: Vec<_> = there.into_iter().filter(|f| !found(f)).collect();
            assert!(gone.is_empty(), "gone {gone:?}, {}", story());
        }
        if let Some(all) = all {
            assert_eq!(all, home.snapshot(), "only a look, {}", story());
        }
    }
}
