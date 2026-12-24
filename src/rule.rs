//! .moyignore: what moy leaves alone. The syntax is the one of .gitignore, and
//! git applies it, so there is no second opinion on what a rule means.

use crate::disk;
use crate::term::reason;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

pub const NAME: &str = ".moyignore";

/// Files with rules, for moy or for git. They are no configs: never linked and
/// never taken.
pub fn is_rules(name: &OsStr) -> bool {
    name == NAME || name == ".gitignore"
}

/// The .moyignore files of one package.
#[derive(Default)]
pub struct Rules {
    pub package: PathBuf,
    /// The folders with such a file, below the package.
    pub dirs: Vec<PathBuf>,
}

impl Rules {
    /// Which of these paths, below home or below the package, are to be left
    /// alone? A folder has to end with a slash.
    pub fn ignored(&self, paths: &[PathBuf]) -> Result<HashSet<PathBuf>, String> {
        if self.dirs.is_empty() || paths.is_empty() {
            return Ok(HashSet::new());
        }
        self.ask(paths)
            .map_err(|why| format!("git cannot read the rules of {NAME}: {why}"))
    }

    /// Git gets a repository of its own, with nothing but the rules in it. So
    /// neither the user's .gitignore files nor any setting of git matter, and
    /// the dotfiles folder does not have to be a repository.
    fn ask(&self, paths: &[PathBuf]) -> Result<HashSet<PathBuf>, String> {
        let temp = Temp::new()?;
        let (git, tree) = (temp.0.join("git"), temp.0.join("tree"));
        let make = |dir: &Path| fs::create_dir_all(dir).map_err(|e| reason(&e));
        for dir in [&git.join("objects"), &git.join("refs"), &tree] {
            make(dir)?;
        }
        let write = |file: &Path, text: &[u8]| fs::write(file, text).map_err(|e| reason(&e));
        write(&git.join("HEAD"), b"ref: refs/heads/main\n")?;
        for dir in &self.dirs {
            let rules = fs::read(self.package.join(dir).join(NAME)).map_err(|e| reason(&e))?;
            make(&tree.join(dir))?;
            write(&tree.join(dir).join(".gitignore"), &rules)?;
        }
        let mut names = Vec::new();
        for path in paths {
            let mut name = path.as_os_str().as_bytes();
            if let Some(dir) = name.strip_suffix(b"/") {
                // A rule like `cache/` is only for folders, so git has to see one.
                make(&tree.join(path))?;
                name = dir;
            }
            // A name may start with `:`, which means something else to git.
            names.extend_from_slice(b"./");
            names.extend_from_slice(name);
            names.push(0);
        }

        let case = cfg!(target_os = "macos");
        let mut git = Command::new("git")
            .args(["-c", "core.excludesFile=/dev/null"])
            .args(["-c", &format!("core.ignoreCase={case}")])
            .args(["check-ignore", "-z", "--stdin"])
            .current_dir(&tree)
            .env("GIT_DIR", &git)
            .env("GIT_WORK_TREE", &tree)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env_remove("GIT_LITERAL_PATHSPECS")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_COMMON_DIR")
            .env_remove("GIT_OBJECT_DIRECTORY")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| reason(&e))?;
        // In a thread: git answers while it is still reading.
        let mut stdin = git.stdin.take().ok_or("no input")?;
        let writer = std::thread::spawn(move || stdin.write_all(&names));
        let done = git.wait_with_output().map_err(|e| reason(&e))?;
        let _ = writer.join();
        // 0: some are ignored, 1: none.
        if !matches!(done.status.code(), Some(0 | 1)) {
            return Err(done.status.to_string());
        }
        let answer = done.stdout.split(|b| *b == 0);
        let answer = answer.filter_map(|n| n.strip_prefix(b"./"));
        Ok(answer
            .map(|n| PathBuf::from(OsStr::from_bytes(n)))
            .collect())
    }
}

/// A new folder for a moment, only for this user.
struct Temp(PathBuf);

impl Temp {
    fn new() -> Result<Temp, String> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        loop {
            let n = COUNT.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("moy-{}-{n}", std::process::id()));
            if disk::exists(&dir) {
                continue;
            }
            fs::DirBuilder::new()
                .mode(0o700)
                .create(&dir)
                .map_err(|e| reason(&e))?;
            return Ok(Temp(dir));
        }
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
