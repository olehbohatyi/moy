//! The dotfiles folder: where it is, what is in it, and what should link where.

use crate::cnfg;
use crate::disk;
use crate::rule::{self, Rules};
use crate::term::{Ui, reason};
use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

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

/// In any case: macOS takes `.SSH` and `.ssh` for the same folder.
pub fn is_shared(rel: &Path) -> bool {
    SHARED
        .iter()
        .any(|s| rel.as_os_str().eq_ignore_ascii_case(s))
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
    /// In .moyignore: not attached, and only shown while it is.
    pub ignored: bool,
}

pub struct Package {
    pub name: String,
    pub links: Vec<Link>,
    /// A link inside the package. Then the package is not attached.
    pub stray: Option<PathBuf>,
    pub rules: Rules,
}

impl Package {
    pub fn empty(name: &str) -> Package {
        Package {
            name: name.into(),
            links: Vec::new(),
            stray: None,
            rules: Rules::default(),
        }
    }

    /// Add a link in its place.
    fn add(&mut self, link: Link) {
        let at = self.links.partition_point(|l| l.rel < link.rel);
        self.links.insert(at, link);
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
    /// Our own link, but the file it leads to is gone from the dotfiles folder.
    Orphaned(PathBuf),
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

    /// The name of a package as it is on the disk.
    pub fn real_name(&self, name: &str) -> String {
        let real = disk::real_names(&self.root, Path::new(name));
        real.to_str().unwrap_or(name).into()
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
        for (name, link) in self.orphans(ui) {
            match all.iter_mut().find(|p| p.name == name) {
                Some(package) => package.add(link),
                None => {
                    let mut package = Package::empty(&name);
                    package.add(link);
                    all.push(package);
                }
            }
        }
        all.sort_by(|a, b| (a.name == "moy", &a.name).cmp(&(b.name == "moy", &b.name)));
        Ok(all)
    }

    /// One package with its dead links. None if there is nothing of this name.
    pub fn named(&self, ui: &Ui, name: &str) -> Result<Option<Package>, String> {
        let there = self.root.join(name).is_dir();
        let mut package = match there {
            true => self.package(ui, name)?,
            false => Package::empty(name),
        };
        let orphans = self.orphans(ui).into_iter();
        orphans
            .filter(|(of, _)| of == name)
            .for_each(|(_, link)| package.add(link));
        Ok((there || !package.links.is_empty()).then_some(package))
    }

    /// What attach does with files it does not attach, in .moyignore or in a
    /// package to `skip`: only their dead links are left to remove. A dead link
    /// of a whole folder is one link, unless a file in it is wanted, which opens
    /// the folder. `dead` has the ones found so far, in all packages.
    pub fn unwanted(&self, ui: &Ui, package: &mut Package, skip: bool, dead: &mut Vec<PathBuf>) {
        if skip {
            package.stray = None;
        }
        let all = std::mem::take(&mut package.links).into_iter();
        let (unwanted, wanted): (Vec<_>, Vec<_>) = all.partition(|l| skip || l.ignored);
        package.links = wanted;
        for link in unwanted {
            let mut gone = match self.state(ui, &link) {
                State::Orphaned(_) => link,
                State::Folded(folder) if !folder.target.exists() => folder,
                _ if skip => continue,
                _ => {
                    package.add(link);
                    continue;
                }
            };
            let opened = package.links.iter().any(|l| l.rel.starts_with(&gone.rel));
            if !opened && !dead.contains(&gone.rel) {
                dead.push(gone.rel.clone());
                gone.ignored = true;
                package.add(gone);
            }
        }
    }

    /// Links of moy to files that are gone from the dotfiles folder, with the
    /// name of the package. Nothing remembers them, so this looks into the home
    /// folder and into each folder there that a package has too.
    fn orphans(&self, ui: &Ui) -> Vec<(String, Link)> {
        if !all_shared() {
            return Vec::new();
        }
        let roots = disk::names(&self.root, &|kind| kind.is_dir()).into_iter();
        let roots: Vec<PathBuf> = roots
            .filter(|name| !name.to_string_lossy().starts_with('.'))
            .map(|name| self.root.join(name))
            .collect();
        let mut folders = BTreeSet::from([PathBuf::new()]);
        for root in &roots {
            disk::folders_below(root, Path::new(""), &mut folders);
        }
        let mut found = Vec::new();
        for folder in folders {
            let dir = ui.home.join(&folder);
            for name in disk::names(&dir, &|kind| kind.is_symlink()) {
                let (rel, target) = (folder.join(&name), dir.join(&name));
                let Some(source) = self.orphan(&target, &rel) else {
                    continue;
                };
                let package = source.strip_prefix(&self.root).ok();
                let package = package.and_then(|p| p.iter().next()?.to_str());
                // If another package has this file, or a file below it, the state
                // of its own link tells about this one.
                let taken = roots.iter().any(|root| {
                    let mut files = Vec::new();
                    if root.join(&rel).is_dir() {
                        disk::files_below(root, &rel, &|_| true, 1, &mut files);
                    }
                    !files.is_empty() || root.join(&rel).is_file()
                });
                if let (Some(package), false) = (package, taken) {
                    let link = self.link(ui, package, &rel);
                    if self.foreign_above(ui, &link).is_none() {
                        found.push((package.to_string(), link));
                    }
                }
            }
        }
        found
    }

    /// Where the link `target` leads to, if moy or GNU Stow made it and the file
    /// is gone. A link by hand to another path of the dotfiles is not ours.
    fn orphan(&self, target: &Path, rel: &Path) -> Option<PathBuf> {
        let to = fs::read_link(target).ok()?;
        // The system may find something where the text of the link does not.
        if target.exists() {
            return None;
        }
        // Stow makes relative links.
        let to = match to.is_absolute() {
            true => clean(&to),
            false => clean(&target.parent()?.canonicalize().ok()?.join(to)),
        };
        let mut parts = to.strip_prefix(&self.root).ok()?.components();
        let package = parts.next()?;
        if parts.as_path() != rel || package.as_os_str().to_string_lossy().starts_with('.') {
            return None;
        }
        // Only if it is really gone, and not if it just cannot be read.
        use std::io::ErrorKind::{NotADirectory, NotFound};
        let gone = fs::symlink_metadata(&to).err()?;
        matches!(gone.kind(), NotFound | NotADirectory).then_some(to)
    }

    pub fn package(&self, ui: &Ui, name: &str) -> Result<Package, String> {
        let dir = self.root.join(name);
        let mut package = Package {
            name: name.into(),
            links: Vec::new(),
            stray: disk::find(&dir, &|_, meta| meta.is_symlink()),
            rules: Rules::default(),
        };
        if package.stray.as_ref() != Some(&dir) {
            collect(ui, &dir, Path::new(""), &mut package)?;
            package.rules.package = dir;
        }
        let rels: Vec<PathBuf> = package.links.iter().map(|l| l.rel.clone()).collect();
        let ignored = package.rules.ignored(&rels)?;
        for link in &mut package.links {
            // Without its own link moy would not find the folder again.
            let own = name == "moy" && link.rel == Path::new(OWN).join(TOML);
            link.ignored |= !own && ignored.contains(&link.rel);
        }
        Ok(package)
    }

    pub fn link(&self, ui: &Ui, package: &str, rel: &Path) -> Link {
        Link {
            rel: rel.into(),
            source: self.root.join(package).join(rel),
            target: ui.home.join(rel),
            ignored: false,
        }
    }

    /// The folder above `link` that is linked as a whole into its package, or
    /// into the same place of a package where it is gone.
    fn folder_link(&self, ui: &Ui, link: &Link) -> Option<Link> {
        let package = link.source.ancestors().nth(link.rel.components().count())?;
        folders_above(&link.rel).into_iter().find_map(|rel| {
            let (source, target) = (package.join(&rel), ui.home.join(&rel));
            let folded = target.is_symlink()
                && match target.canonicalize() {
                    Ok(real) => real == source,
                    Err(_) => self.orphan(&target, &rel).is_some(),
                };
            folded.then_some(Link {
                rel,
                source,
                target,
                ignored: false,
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
    pub fn news(
        &self,
        ui: &Ui,
        packages: &[Package],
        links: &[&Link],
    ) -> Vec<(PathBuf, usize, usize)> {
        let in_package = |rel: &Path| {
            let mut all = packages.iter();
            all.any(|p| disk::exists(&self.root.join(&p.name).join(rel)))
        };
        let good = |rel: &Path| {
            let mut parts = rel.iter();
            !parts.any(|part| disk::is_backup(&part.to_string_lossy()))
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
                    // Links are no news, and looking for each of them in every
                    // package would take long.
                    if meta.is_symlink()
                        || name == ".DS_Store"
                        || name == ".git"
                        || rule::is_rules(&name)
                        || in_package(&rel)
                    {
                        continue;
                    } else if meta.is_dir() {
                        dirs.push(rel);
                    } else if meta.is_file() && good(&rel) {
                        files.push(rel);
                    }
                }
                // The rules of every package with this folder count.
                let owners: Vec<&Package> = packages
                    .iter()
                    .filter(|p| self.root.join(&p.name).join(&folder).is_dir())
                    .collect();
                let mut ask = files.clone();
                ask.extend(dirs.iter().map(|dir| dir.join("")));
                let ignored = Repo::ignored_by(&owners, &ask);
                files.retain(|f| !ignored.contains(f));
                // An ignored folder is not even read: a cache may have thousands
                // of files. In the others the first good file is enough.
                dirs.retain(|dir| !ignored.contains(dir));
                let firsts: Vec<PathBuf> = dirs.iter().flat_map(|dir| below(dir, 1)).collect();
                let ignored = Repo::ignored_by(&owners, &firsts);
                dirs.retain(|dir| {
                    let Some(first) = firsts.iter().find(|f| f.starts_with(dir)) else {
                        return false;
                    };
                    if !ignored.contains(first) {
                        return true;
                    }
                    let all = below(dir, usize::MAX);
                    let ignored = Repo::ignored_by(&owners, &all);
                    all.iter().any(|f| !ignored.contains(f))
                });
                let (files, dirs) = (files.len(), dirs.len());
                (files + dirs > 0).then_some((folder, files, dirs))
            })
            .collect()
    }

    /// Which of these paths below home does one of the packages ignore?
    fn ignored_by(packages: &[&Package], rels: &[PathBuf]) -> HashSet<PathBuf> {
        let all = packages.iter().map(|p| p.rules.ignored(rels));
        all.flat_map(Result::unwrap_or_default).collect()
    }

    pub fn state(&self, ui: &Ui, link: &Link) -> State {
        if all_shared() {
            // Most links are fine, and this tells it with the least work: the
            // link is just as moy makes it, its file is there, and no folder
            // around the two is a link. Anything else is looked at more closely below.
            let real = ui.real_home().join(&link.rel);
            let above = link.target.parent().and_then(|p| p.canonicalize().ok());
            // As text: for a path, a slash at the end makes no difference.
            let same = |to: PathBuf| to.as_os_str() == link.source.as_os_str();
            let inside = |p: &&Path| *p != self.root;
            if fs::read_link(&link.target).is_ok_and(same)
                && fs::symlink_metadata(&link.source).is_ok_and(|m| m.is_file())
                && above.as_deref() == real.parent()
                && !real.starts_with(&self.root)
                && !link
                    .source
                    .ancestors()
                    .skip(1)
                    .take_while(inside)
                    .any(Path::is_symlink)
            {
                return State::Attached { own: true };
            }
            // First, so that nothing changes behind such a link. Also for what is
            // not in a package yet: nothing is taken from there.
            if let Some((above, to)) = self.foreign_above(ui, link) {
                let (above, to) = (ui.show(&above), ui.show(&to));
                return State::Blocked(format!("{above} is a link to {to}"));
            }
            if disk::exists(&link.source)
                && let Some(folder) = self.folder_link(ui, link)
            {
                return State::Folded(folder);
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
            if all_shared()
                && let Some(source) = self.orphan(&link.target, &link.rel)
            {
                return State::Orphaned(source);
            }
            return match fs::read_link(&link.target) {
                Ok(to) => State::Foreign(link.target.parent().unwrap_or(above).join(to)),
                Err(e) => State::Blocked(reason(&e)),
            };
        }
        if disk::same_inode(&link.target, &link.source) {
            return State::Attached { own: false };
        }
        if let Ok(real) = link.target.canonicalize()
            && self.root.starts_with(real)
        {
            return State::Blocked("your dotfiles folder is inside it".into());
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

fn collect(ui: &Ui, dir: &Path, rel: &Path, package: &mut Package) -> Result<(), String> {
    for (name, source) in disk::entries(&dir.join(rel))? {
        if name == ".git" || name == ".DS_Store" {
            continue;
        }
        let rules = all_shared() && rule::is_rules(&name);
        if rules && name == rule::NAME {
            package.rules.dirs.push(rel.into());
        }
        let rel = rel.join(&name);
        let meta = fs::symlink_metadata(&source)
            .map_err(|e| format!("{}: {}", ui.show(&source), reason(&e)))?;
        if meta.is_dir() && (all_shared() || is_shared(&rel)) {
            collect(ui, dir, &rel, package)?;
        } else if meta.is_dir() || meta.is_file() {
            package.links.push(Link {
                // No config, but a link made by an earlier version is worth a line.
                ignored: rules,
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
    Ok(clean(&full))
}

/// A typed path below the home folder, with the names as they are on the disk.
pub fn below_home(ui: &Ui, path: &Path) -> Option<PathBuf> {
    let rel = match ui.below_home(path) {
        Some(rel) => rel.to_path_buf(),
        // The home folder itself may be typed in another case.
        None => {
            let root = Path::new("/");
            let real = root.join(disk::real_names(root, path.strip_prefix(root).ok()?));
            ui.below_home(&real)?.to_path_buf()
        }
    };
    Some(disk::real_names(&ui.home, &rel))
}

/// Resolve `.` and `..` in the text of a path, without following links.
fn clean(path: &Path) -> PathBuf {
    let mut clean = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::ParentDir => {
                clean.pop();
            }
            std::path::Component::CurDir => {}
            part => clean.push(part),
        }
    }
    clean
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
