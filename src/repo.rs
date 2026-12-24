//! The dotfiles folder: where it is, what is in it, and what should link where.

use crate::cnfg;
use crate::disk;
use crate::term::{reason, Ui};
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Every folder is shared: moy goes inside and links only files.
///
/// deprecated: MOY_LIST=1 brings back the way of 0.1.0, where only the folders
/// in SHARED are shared and any other folder gets one link as a whole. To be
/// removed together with everything that is marked as deprecated.
pub fn all_shared() -> bool {
    std::env::var_os("MOY_LIST").is_none_or(|v| v != "1")
}

/// Folders of many programs. They are never moved into a package as a whole,
/// may be links to somewhere else, and stay when they are empty.
///
/// deprecated: as the list of folders that moy goes inside.
const SHARED: &[&str] = &[
    ".config",
    ".config/systemd",
    ".config/systemd/user",
    ".gnupg",
    ".local",
    ".local/bin",
    ".local/lib",
    ".local/share",
    ".local/share/applications",
    ".local/state",
    ".ssh",
    "Library",
    "Library/Application Support",
    "Library/Fonts",
    "Library/LaunchAgents",
    "Library/Preferences",
];

/// moy's own folder, inside its package and below home.
pub const OWN: &str = ".config/moy";
pub const TOML: &str = "moy.toml";

pub fn is_shared(rel: &Path) -> bool {
    SHARED.iter().any(|s| Path::new(s) == rel)
}

/// The part of `rel` that gets the link: `.config/nvim/init.lua` is reached
/// through a link at `.config/nvim`.
///
/// deprecated: only for MOY_LIST=1. Otherwise every file has its own link.
pub fn link_point(rel: &Path) -> PathBuf {
    let mut point = PathBuf::new();
    for part in rel.components() {
        point.push(part);
        if !is_shared(&point) {
            break;
        }
    }
    point
}

pub struct Repo {
    /// Real path, without links.
    pub root: PathBuf,
}

/// One link that should exist.
pub struct Link {
    /// Below home, and below the package.
    pub rel: PathBuf,
    /// In the package.
    pub source: PathBuf,
    /// In the system.
    pub target: PathBuf,
}

pub struct Package {
    pub name: String,
    pub links: Vec<Link>,
    /// A link inside the package. Then the package is not attached.
    pub stray: Option<PathBuf>,
}

impl Package {
    pub fn empty(name: &str) -> Package {
        Package {
            name: name.into(),
            links: Vec::new(),
            stray: None,
        }
    }
}

pub enum State {
    Detached,
    /// `own` is false if a folder above is the link, not the path itself.
    Attached {
        own: bool,
    },
    File,
    Folder,
    /// A folder above is linked as a whole, by moy 0.1.0 or GNU Stow. Attach
    /// makes it a normal folder with a link for each file.
    Folded(Link),
    /// A link to somewhere else.
    Foreign(PathBuf),
    /// Nothing moy can solve; the reason.
    Blocked(String),
}

impl Repo {
    /// The folder moy was configured with. None before the first run.
    pub fn configured(ui: &Ui) -> Option<Repo> {
        Repo::remembered(ui).map(|root| Repo { root })
    }

    /// Any folder may be chosen, except home and what is above it: there every
    /// folder would become a package.
    pub fn choose(ui: &Ui, path: &Path) -> Result<Repo, String> {
        let root = path
            .canonicalize()
            .map_err(|e| format!("{}: {}", ui.show(path), reason(&e)))?;
        if !root.is_dir() {
            return Err(format!("{} is not a folder", ui.show(path)));
        }
        if ui.real_home().starts_with(&root) {
            return Err(format!("{} cannot be the dotfiles folder", ui.show(path)));
        }
        Ok(Repo { root })
    }

    /// moy's own link leads to <root>/moy/.config/moy/moy.toml, so it also says
    /// where the folder is.
    fn remembered(ui: &Ui) -> Option<PathBuf> {
        let own = Path::new(OWN).join(TOML);
        if let Ok(real) = ui.home.join(&own).canonicalize() {
            // A plain file, not a link. Matters if the user is called moy.
            if real != ui.real_home().join(&own) {
                let root = real.to_str()?.strip_suffix("/moy/.config/moy/moy.toml");
                if let Some(root) = root.map(PathBuf::from).filter(|r| r.is_dir()) {
                    return Some(root);
                }
            }
        }
        Repo::remembered_by_folder(ui)
    }

    /// deprecated: moy 0.1.0 linked its whole folder. Still needed to find the
    /// dotfiles of somebody who comes from there.
    fn remembered_by_folder(ui: &Ui) -> Option<PathBuf> {
        let real = ui.home.join(OWN).canonicalize().ok()?;
        // A plain folder, not a link. Matters if the user is called moy.
        if real == ui.real_home().join(OWN) {
            return None;
        }
        let root = real.to_str()?.strip_suffix("/moy/.config/moy")?;
        Some(root.into()).filter(|r: &PathBuf| r.is_dir())
    }

    pub fn own_folder(&self) -> PathBuf {
        self.root.join("moy").join(OWN)
    }

    /// Packages that moy.toml skips on this system.
    pub fn skipped(&self) -> Result<Vec<String>, String> {
        let path = self.own_folder().join("moy.toml");
        match fs::read_to_string(&path) {
            Ok(text) => cnfg::skipped(&text, std::env::consts::OS),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(format!("moy.toml: {}", reason(&e))),
        }
    }

    /// All packages, sorted, with moy itself last.
    pub fn packages(&self, ui: &Ui) -> Result<Vec<Package>, String> {
        let mut all = Vec::new();
        for (name, path) in disk::entries(&self.root)? {
            let Some(name) = name.to_str().filter(|n| !n.starts_with('.')) else {
                continue;
            };
            // Files next to the packages, like README.md, are fine.
            if path.is_dir() {
                all.push(self.package(ui, name)?);
            }
        }
        all.sort_by_key(|p| p.name == "moy");
        Ok(all)
    }

    pub fn package(&self, ui: &Ui, name: &str) -> Result<Package, String> {
        let dir = self.root.join(name);
        let mut package = Package {
            name: name.into(),
            links: Vec::new(),
            stray: disk::find(&dir, &|_, meta| meta.is_symlink()),
        };
        if package.stray.as_ref() != Some(&dir) {
            collect(ui, &dir, Path::new(""), &mut package.links)?;
        }
        Ok(package)
    }

    pub fn link(&self, ui: &Ui, package: &str, rel: &Path) -> Link {
        Link {
            rel: rel.into(),
            source: self.root.join(package).join(rel),
            target: ui.home.join(rel),
        }
    }

    /// The folder above `link` that is linked as a whole into its package.
    fn folder_link(&self, ui: &Ui, link: &Link) -> Option<Link> {
        let package = link.source.ancestors().nth(link.rel.components().count())?;
        folders_above(&link.rel).into_iter().find_map(|rel| {
            let (source, target) = (package.join(&rel), ui.home.join(&rel));
            let folded = target.is_symlink() && target.canonicalize().ok()? == source;
            folded.then_some(Link {
                rel,
                source,
                target,
            })
        })
    }

    /// A folder above `link` that the user has linked to somewhere else.
    /// Working there would change files that are not below home.
    fn foreign_above(&self, ui: &Ui, link: &Link) -> Option<(PathBuf, PathBuf)> {
        folders_above(&link.rel).into_iter().find_map(|rel| {
            let above = ui.home.join(&rel);
            if is_shared(&rel) || !above.is_symlink() {
                return None;
            }
            let real = above.canonicalize().ok()?;
            (!real.starts_with(&self.root)).then_some((above, real))
        })
    }

    /// The links of a package as they are on disk now: a folder that is still
    /// linked as a whole is one link.
    pub fn placed(&self, ui: &Ui, package: Package) -> Package {
        let mut links: Vec<Link> = Vec::new();
        for link in package.links {
            let link = match self.state(ui, &link) {
                State::Folded(folder) => folder,
                _ => link,
            };
            if links.iter().all(|l| l.rel != link.rel) {
                links.push(link);
            }
        }
        Package { links, ..package }
    }

    /// Folders directly around these links, without those of many programs and
    /// without links.
    fn folders(&self, ui: &Ui, links: &[&Link]) -> Vec<PathBuf> {
        let mut all: Vec<PathBuf> = Vec::new();
        for rel in links.iter().filter_map(|l| l.rel.parent()) {
            if rel.as_os_str().is_empty() || is_shared(rel) || all.iter().any(|f| f == rel) {
                continue;
            }
            let real = ui.home.join(rel).canonicalize();
            if real.ok() == Some(ui.real_home().join(rel)) {
                all.push(rel.into());
            }
        }
        all
    }

    /// Folders around these links that have something new, with the number of
    /// files and of folders directly in them. Only for a notice, so what
    /// cannot be read or asked is left out.
    pub fn news(&self, ui: &Ui, links: &[&Link]) -> Vec<(PathBuf, usize, usize)> {
        let packages: Vec<PathBuf> = disk::entries(&self.root)
            .unwrap_or_default()
            .into_iter()
            .map(|(name, _)| name.into())
            .collect();
        let in_package = |rel: &Path| {
            let mut all = packages.iter();
            all.any(|p| disk::exists(&self.root.join(p).join(rel)))
        };
        let good = |rel: &Path, path: &Path| {
            let name = rel.file_name().unwrap_or_default();
            !disk::is_backup(&name.to_string_lossy()) && !disk::is_private(rel, path)
        };
        let below = |dir: &Path, limit| {
            let mut files = Vec::new();
            disk::files_below(&ui.home, dir, &good, limit, &mut files);
            files
        };
        self.folders(ui, links)
            .into_iter()
            .filter_map(|folder| {
                let mut files = Vec::new();
                let mut dirs = Vec::new();
                for (name, path) in disk::entries(&ui.home.join(&folder)).unwrap_or_default() {
                    let rel = folder.join(&name);
                    let Ok(meta) = fs::symlink_metadata(&path) else {
                        continue;
                    };
                    if name == ".DS_Store" || name == ".git" || in_package(&rel) {
                        continue;
                    } else if meta.is_dir() {
                        // One file is enough, and a cache may have thousands.
                        dirs.extend(below(&rel, 1).pop().map(|first| (rel, first)));
                    } else if meta.is_file() && good(&rel, &path) {
                        files.push(rel);
                    }
                }
                // The rules of every package with this folder count.
                let owners: Vec<&PathBuf> = packages
                    .iter()
                    .filter(|p| self.root.join(p).join(&folder).is_dir())
                    .collect();
                let mut ask = files.clone();
                ask.extend(dirs.iter().map(|(_, first)| first.clone()));
                // With a slash at the end git knows that it is a folder.
                ask.extend(dirs.iter().map(|(dir, _)| dir.join("")));
                let ignored = self.ignored_by(&owners, &ask);
                files.retain(|f| !ignored.contains(f));
                dirs.retain(|(dir, first)| {
                    if !ignored.contains(first) {
                        return true;
                    }
                    if ignored.contains(dir) {
                        return false;
                    }
                    let all = below(dir, usize::MAX);
                    let ignored = self.ignored_by(&owners, &all);
                    all.iter().any(|f| !ignored.contains(f))
                });
                let (files, dirs) = (files.len(), dirs.len());
                (files + dirs > 0).then_some((folder, files, dirs))
            })
            .collect()
    }

    /// Which of these paths below home does git ignore in one of the packages?
    fn ignored_by(&self, packages: &[&PathBuf], rels: &[PathBuf]) -> HashSet<PathBuf> {
        let names: Vec<PathBuf> = packages
            .iter()
            .flat_map(|p| rels.iter().map(|rel| p.join(rel)))
            .collect();
        let ignored = self.ignored(&names).unwrap_or_default();
        ignored
            .iter()
            .map(|name| name.components().skip(1).collect())
            .collect()
    }

    /// Which of these files, below the dotfiles folder, does git ignore? Git
    /// knows its own rules best. Without a git repository it is none.
    pub fn ignored(&self, files: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
        use std::os::unix::ffi::OsStrExt;
        if files.is_empty() || !self.root.ancestors().any(|d| disk::exists(&d.join(".git"))) {
            return Ok(Vec::new());
        }
        let fail = |why: String| format!("git cannot tell what it ignores: {why}");
        let mut git = Command::new("git")
            .args(["check-ignore", "-z", "--stdin"])
            .current_dir(&self.root)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| fail(reason(&e)))?;
        let mut names = Vec::new();
        for file in files {
            names.extend_from_slice(file.as_os_str().as_bytes());
            names.push(0);
        }
        // In a thread: git answers while it is still reading.
        let mut stdin = git.stdin.take().ok_or_else(|| fail("no input".into()))?;
        let writer = std::thread::spawn(move || stdin.write_all(&names));
        let done = git.wait_with_output().map_err(|e| fail(reason(&e)))?;
        let _ = writer.join();
        // 0: some are ignored, 1: none.
        if !matches!(done.status.code(), Some(0 | 1)) {
            return Err(fail(done.status.to_string()));
        }
        let answer = done.stdout.split(|b| *b == 0).filter(|n| !n.is_empty());
        Ok(answer
            .map(|n| PathBuf::from(std::ffi::OsStr::from_bytes(n)))
            .collect())
    }

    pub fn state(&self, ui: &Ui, link: &Link) -> State {
        if all_shared() {
            // First, so that nothing changes behind such a link. Also for what is
            // not in a package yet: nothing is taken from there.
            if let Some((above, to)) = self.foreign_above(ui, link) {
                let (above, to) = (ui.show(&above), ui.show(&to));
                return State::Blocked(format!("{above} is a link to {to}"));
            }
            if disk::exists(&link.source) {
                if let Some(folder) = self.folder_link(ui, link) {
                    return State::Folded(folder);
                }
            }
        }
        // The nearest folder above that exists.
        let mut above = link.target.parent();
        while let Some(dir) = above {
            if disk::exists(dir) {
                break;
            }
            above = dir.parent();
        }
        let Some(above) = above else {
            return State::Blocked("no folder above it".into());
        };
        if !above.is_dir() {
            return State::Blocked(format!("{} is not a folder", ui.show(above)));
        }
        match above.canonicalize() {
            Err(e) => return State::Blocked(format!("{}: {}", ui.show(above), reason(&e))),
            // Working here would change the dotfiles folder itself.
            Ok(real) if real.starts_with(&self.root) => {
                return if disk::same_inode(&link.target, &link.source) {
                    State::Attached { own: false }
                } else {
                    State::Blocked(format!("{} is inside your dotfiles", ui.show(above)))
                };
            }
            Ok(_) => {}
        }

        let meta = match fs::symlink_metadata(&link.target) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return State::Detached,
            Err(e) => return State::Blocked(reason(&e)),
            Ok(meta) => meta,
        };
        if meta.is_symlink() {
            if link.target.canonicalize().ok() == Some(link.source.clone()) {
                return State::Attached { own: true };
            }
            return match fs::read_link(&link.target) {
                Ok(to) => State::Foreign(link.target.parent().unwrap_or(above).join(to)),
                Err(e) => State::Blocked(reason(&e)),
            };
        }
        if disk::same_inode(&link.target, &link.source) {
            return State::Attached { own: false };
        }
        if let Ok(real) = link.target.canonicalize() {
            if self.root.starts_with(real) {
                return State::Blocked("your dotfiles folder is inside it".into());
            }
        }
        if meta.is_dir() {
            State::Folder
        } else {
            State::File
        }
    }
}

/// `.a/b/c` gives `.a` and `.a/b`.
fn folders_above(rel: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = rel.ancestors().skip(1).map(PathBuf::from).collect();
    all.retain(|p| !p.as_os_str().is_empty());
    all.reverse();
    all
}

fn collect(ui: &Ui, dir: &Path, rel: &Path, links: &mut Vec<Link>) -> Result<(), String> {
    for (name, source) in disk::entries(&dir.join(rel))? {
        if name == ".git" || name == ".DS_Store" {
            continue;
        }
        let rel = rel.join(&name);
        let meta = fs::symlink_metadata(&source)
            .map_err(|e| format!("{}: {}", ui.show(&source), reason(&e)))?;
        if meta.is_dir() && (all_shared() || is_shared(&rel)) {
            collect(ui, dir, &rel, links)?;
        } else if meta.is_dir() || meta.is_file() {
            links.push(Link {
                target: ui.home.join(&rel),
                rel,
                source,
            });
        }
    }
    Ok(())
}

/// Make a typed path absolute: `~`, `.` and `..`, without following links.
pub fn expand(ui: &Ui, path: &Path) -> Result<PathBuf, String> {
    let full = match path.strip_prefix("~") {
        Ok(rest) => ui.home.join(rest),
        Err(_) => std::env::current_dir()
            .map_err(|e| format!("current folder: {}", reason(&e)))?
            .join(path),
    };
    let mut clean = PathBuf::new();
    for part in full.components() {
        match part {
            std::path::Component::ParentDir => {
                clean.pop();
            }
            std::path::Component::CurDir => {}
            part => clean.push(part),
        }
    }
    Ok(clean)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_go_below_shared_folders() {
        for (path, point) in [
            (".zshrc", ".zshrc"),
            (".abc/x/y", ".abc"),
            (".config/nvim/init.lua", ".config/nvim"),
            (".config/starship.toml", ".config/starship.toml"),
            (".ssh/config", ".ssh/config"),
            (".local/share/foo/bar", ".local/share/foo"),
            (
                "Library/Application Support/Code/User",
                "Library/Application Support/Code",
            ),
            (".config", ".config"),
        ] {
            assert_eq!(link_point(Path::new(path)), Path::new(point));
        }
    }
}
