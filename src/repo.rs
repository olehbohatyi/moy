//! The dotfiles folder: where it is, what is in it, and what should link where.

use crate::cnfg;
use crate::disk;
use crate::term::{reason, Ui};
use std::fs;
use std::path::{Path, PathBuf};

/// Folders shared by many programs. moy goes inside them and never links
/// them as a whole.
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

pub fn is_shared(rel: &Path) -> bool {
    SHARED.iter().any(|s| Path::new(s) == rel)
}

/// The part of `rel` that gets the link: `.config/nvim/init.lua` is reached
/// through a link at `.config/nvim`.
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

    /// moy's own link leads to <root>/moy/.config/moy, so it also says where
    /// the folder is.
    fn remembered(ui: &Ui) -> Option<PathBuf> {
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

    pub fn state(&self, ui: &Ui, link: &Link) -> State {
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

fn collect(ui: &Ui, dir: &Path, rel: &Path, links: &mut Vec<Link>) -> Result<(), String> {
    for (name, source) in disk::entries(&dir.join(rel))? {
        if name == ".git" || name == ".DS_Store" {
            continue;
        }
        let rel = rel.join(&name);
        let meta = fs::symlink_metadata(&source)
            .map_err(|e| format!("{}: {}", ui.show(&source), reason(&e)))?;
        if meta.is_dir() && is_shared(&rel) {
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
