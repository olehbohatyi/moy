//! File work. Everything that changes the disk is here.

use crate::rule::is_rules;
use crate::term::{reason, show};
use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, DirEntryExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub fn exists(path: &Path) -> bool {
    // Not Path::exists: a dead link is still something.
    fs::symlink_metadata(path).is_ok()
}

pub fn at(path: &Path, e: io::Error) -> String {
    format!("{}: {}", show(path), reason(&e))
}

/// Folder entries, sorted by name.
pub fn entries(dir: &Path) -> Result<Vec<(OsString, PathBuf)>, String> {
    let mut all = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| at(dir, e))? {
        let entry = entry.map_err(|e| at(dir, e))?;
        all.push((entry.file_name(), entry.path()));
    }
    all.sort();
    Ok(all)
}

/// The path `rel` below `dir` with the names as they are on the disk. macOS
/// finds `.zshrc` also as `.ZSHRC`, but a link and a package need the real name.
/// What is not there keeps the name it was given.
pub fn real_names(dir: &Path, rel: &Path) -> PathBuf {
    let mut real = PathBuf::new();
    for part in rel {
        let name = real_name(&dir.join(&real), part);
        real.push(name.as_deref().unwrap_or(part));
    }
    real
}

/// None if nothing is there, or if the folder cannot be read.
fn real_name(dir: &Path, name: &OsStr) -> Option<OsString> {
    let meta = fs::symlink_metadata(dir.join(name)).ok()?;
    let mut found = None;
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let real = entry.file_name();
        if real == name {
            return Some(real);
        }
        // Hard links are one file with many names: the same letters win.
        let alike = real.to_string_lossy().to_lowercase() == name.to_string_lossy().to_lowercase();
        if alike || (found.is_none() && entry.ino() == meta.ino()) {
            found = Some(real);
        }
    }
    found
}

// ---------------------------------------------------------------- comparing

/// Same size, same bytes, same executable bits. Dates do not matter.
pub fn same_file(a: &Path, b: &Path) -> Result<bool, String> {
    let (ma, mb) = (
        fs::symlink_metadata(a).map_err(|e| at(a, e))?,
        fs::symlink_metadata(b).map_err(|e| at(b, e))?,
    );
    if !ma.is_file() || !mb.is_file() || ma.len() != mb.len() {
        return Ok(false);
    }
    if (ma.mode() ^ mb.mode()) & 0o111 != 0 {
        return Ok(false);
    }
    let mut fa = File::open(a).map_err(|e| at(a, e))?;
    let mut fb = File::open(b).map_err(|e| at(b, e))?;
    let (mut ba, mut bb) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024]);
    loop {
        let n = fa.read(&mut ba).map_err(|e| at(a, e))?;
        if n == 0 {
            return Ok(fb.read(&mut bb[..1]).map_err(|e| at(b, e))? == 0);
        }
        if fb.read_exact(&mut bb[..n]).is_err() || ba[..n] != bb[..n] {
            return Ok(false);
        }
    }
}

/// Files or whole folders: the same names, and every file the same.
/// A link anywhere means "not the same".
pub fn same(a: &Path, b: &Path) -> Result<bool, String> {
    let (ma, mb) = (
        fs::symlink_metadata(a).map_err(|e| at(a, e))?,
        fs::symlink_metadata(b).map_err(|e| at(b, e))?,
    );
    if !(ma.is_dir() && mb.is_dir()) {
        return same_file(a, b);
    }
    let (ea, eb) = (entries(a)?, entries(b)?);
    if ea.len() != eb.len() {
        return Ok(false);
    }
    for ((na, pa), (nb, pb)) in ea.iter().zip(&eb) {
        if na != nb || !same(pa, pb)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Are both names the very same thing on disk?
pub fn same_inode(a: &Path, b: &Path) -> bool {
    match (fs::metadata(a), fs::metadata(b)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

/// How a folder in the system differs from the one in the package.
#[derive(Default)]
pub struct Diff {
    pub same: usize,
    pub differs: Vec<PathBuf>,
    /// Only in the system, and may be taken into the package.
    pub extra: Vec<PathBuf>,
    /// Only in the system, and never taken: links, a nested .git.
    pub stays: Vec<(PathBuf, &'static str)>,
    /// Folders inside, and how many new files they have.
    pub skips: Vec<(PathBuf, usize)>,
}

/// What is new in a folder of the system: its own files, and only a number for
/// each folder inside. An ignored folder is not even read. `ignored` gets paths
/// below `system`, and a folder ends with a slash.
pub fn news(
    system: &Path,
    package: &Path,
    ignored: &dyn Fn(&Path) -> bool,
) -> Result<Diff, String> {
    let mut out = Diff::default();
    let mut inside = Vec::new();
    for (name, path) in entries(system)? {
        let sub = PathBuf::from(&name);
        let ours = package.join(&sub);
        let meta = fs::symlink_metadata(&path).map_err(|e| at(&path, e))?;
        if name == ".DS_Store" {
            continue;
        } else if name == ".git" {
            out.stays.push((sub, "git data"));
        } else if is_rules(&name) {
            // Also as a link: moy does not make them any more.
            out.stays.push((sub, "not a config"));
        } else if meta.is_symlink() {
            // A link that is already made is nothing to talk about.
            if path.canonicalize().ok().as_ref() != Some(&ours) {
                out.stays.push((sub, "link"));
            }
        } else if meta.is_dir() {
            inside.push(sub);
        } else if !meta.is_file() {
            out.stays.push((sub, "not a file"));
        } else if exists(&ours) {
            continue;
        } else {
            out.extra.push(sub);
        }
    }
    let (stay, extra) = out.extra.into_iter().partition(|sub| ignored(sub));
    out.extra = extra;
    let mut stay: Vec<PathBuf> = stay;
    for sub in inside {
        let dir = sub.join("");
        if ignored(&dir) {
            stay.push(dir);
            continue;
        }
        let mut files = Vec::new();
        let good = |sub: &Path| !exists(&package.join(sub));
        files_below(system, &sub, &good, usize::MAX, &mut files);
        match files.iter().filter(|f| !ignored(f)).count() {
            0 if files.is_empty() => {}
            0 => stay.push(dir),
            n => out.skips.push((dir, n)),
        }
    }
    let stay = stay.into_iter();
    out.stays.extend(stay.map(|sub| (sub, "in .moyignore")));
    Ok(out)
}

/// Files below `root/sub` that `good` accepts, at any depth, until there are
/// `limit` of them. `good` gets the path below `root`. This is only for
/// counting, so what cannot be read is left out.
pub fn files_below(
    root: &Path,
    sub: &Path,
    good: &dyn Fn(&Path) -> bool,
    limit: usize,
    out: &mut Vec<PathBuf>,
) {
    for (name, path) in entries(&root.join(sub)).unwrap_or_default() {
        if out.len() >= limit {
            return;
        }
        let sub = sub.join(&name);
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if name == ".DS_Store" || name == ".git" || is_rules(&name) {
            continue;
        } else if meta.is_dir() {
            files_below(root, &sub, good, limit, out);
        } else if meta.is_file() && good(&sub) {
            out.push(sub);
        }
    }
}

/// All folders below `root/sub`, as paths below `root`. What cannot be read is
/// left out.
pub fn folders_below(root: &Path, sub: &Path, out: &mut BTreeSet<PathBuf>) {
    for name in names(&root.join(sub), &|kind| kind.is_dir()) {
        if name != ".git" {
            let sub = sub.join(name);
            folders_below(root, &sub, out);
            out.insert(sub);
        }
    }
}

/// Names in a folder that are of one kind. The system tells the kind together
/// with the name, so no file is looked at. What cannot be read is left out.
pub fn names(dir: &Path, kind: &dyn Fn(fs::FileType) -> bool) -> Vec<OsString> {
    let all = fs::read_dir(dir).into_iter().flatten().flatten();
    let mut all: Vec<OsString> = all
        .filter(|entry| entry.file_type().is_ok_and(kind))
        .map(|entry| entry.file_name())
        .collect();
    all.sort();
    all
}

/// deprecated: only for MOY_LIST=1, `news` has taken its place.
///
/// Paths in the result are below the folder.
pub fn diff(system: &Path, package: &Path) -> Result<Diff, String> {
    fn walk(system: &Path, package: &Path, sub: &Path, out: &mut Diff) -> Result<(), String> {
        for (name, path) in entries(&system.join(sub))? {
            let sub = sub.join(&name);
            let ours = package.join(&sub);
            let meta = fs::symlink_metadata(&path).map_err(|e| at(&path, e))?;
            if name == ".DS_Store" {
                continue;
            } else if name == ".git" {
                out.stays.push((sub, "git data"));
            } else if meta.is_symlink() {
                out.stays.push((sub, "link"));
            } else if meta.is_dir() {
                if exists(&ours) && !ours.is_dir() {
                    out.differs.push(sub);
                } else {
                    walk(system, package, &sub, out)?;
                }
            } else if !meta.is_file() {
                out.stays.push((sub, "not a file"));
            } else if exists(&ours) {
                if same_file(&path, &ours)? {
                    out.same += 1;
                } else {
                    out.differs.push(sub);
                }
            } else {
                out.extra.push(sub);
            }
        }
        Ok(())
    }
    let mut out = Diff::default();
    walk(system, package, Path::new(""), &mut out)?;
    Ok(out)
}

/// The first thing below `path` (or `path` itself) for which `bad` is true.
pub fn find(path: &Path, bad: &dyn Fn(&Path, &fs::Metadata) -> bool) -> Option<PathBuf> {
    let meta = fs::symlink_metadata(path).ok()?;
    if bad(path, &meta) {
        return Some(path.to_path_buf());
    }
    if !meta.is_dir() {
        return None;
    }
    entries(path).ok()?.iter().find_map(|(_, p)| find(p, bad))
}

// ------------------------------------------------------------------ backups

fn backup_number(name: &OsStr, of: &OsStr) -> Option<u32> {
    let rest = name.to_str()?.strip_prefix(of.to_str()?)?;
    match rest.strip_prefix(".back")? {
        "" => Some(1),
        n => n.strip_prefix('.')?.parse().ok().filter(|n| *n > 1),
    }
}

/// Is it `<name>.back`, `<name>.back.2` and so on?
pub fn is_backup(name: &str) -> bool {
    let base = match name.rsplit_once('.') {
        Some((base, n)) if n.parse::<u32>().is_ok() => base,
        _ => name,
    };
    base.ends_with(".back")
}

fn newest_number(path: &Path) -> u32 {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return 0;
    };
    let all = entries(dir).unwrap_or_default();
    let numbers = all.iter().filter_map(|(n, _)| backup_number(n, name));
    numbers.max().unwrap_or(0)
}

fn backup_path(path: &Path, number: u32) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".back");
    if number > 1 {
        name.push(format!(".{number}"));
    }
    name.into()
}

/// The newest existing backup of `path`.
pub fn newest_backup(path: &Path) -> Option<PathBuf> {
    match newest_number(path) {
        0 => None,
        n => Some(backup_path(path, n)),
    }
}

/// A free name for the next backup, after all existing ones.
pub fn next_backup(path: &Path) -> PathBuf {
    let mut number = newest_number(path) + 1;
    while exists(&backup_path(path, number)) {
        number += 1;
    }
    backup_path(path, number)
}

// ----------------------------------------------------------------- changing

/// What has to be taken back if a later step fails.
#[derive(Default)]
pub struct Undo {
    /// (now here, was here)
    pub moved: Option<(PathBuf, PathBuf)>,
    /// (source, link) to be linked again
    pub unlinked: Option<(PathBuf, PathBuf)>,
    /// (copy of the old version, file of the package) that has a new version
    pub replaced: Option<(PathBuf, PathBuf)>,
    /// Our own copies.
    pub copied: Vec<PathBuf>,
}

impl Undo {
    pub fn run(&mut self) -> Result<(), String> {
        if let Some((now, was)) = &self.moved {
            move_to_free(now, was)?;
            self.moved = None;
        }
        if let Some((source, link)) = &self.unlinked {
            make_link(source, link)?;
            self.unlinked = None;
        }
        if let Some((old, file)) = &self.replaced {
            let fresh = fresh_copy(old, file)?;
            fs::rename(&fresh, file).map_err(|e| at(file, e))?;
            self.replaced = None;
        }
        // Only after the original is back in its place.
        while let Some(copy) = self.copied.pop() {
            remove(&copy)?;
            // Drop the folders that are empty now; stops at the first that is not.
            let mut dir = copy.parent();
            while let Some(d) = dir {
                if fs::remove_dir(d).is_err() {
                    break;
                }
                dir = d.parent();
            }
        }
        Ok(())
    }
}

fn remove(path: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| at(path, e))?;
    if meta.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
    .map_err(|e| at(path, e))
}

/// Rename, but never over something.
pub fn move_to_free(from: &Path, to: &Path) -> Result<(), String> {
    if exists(to) {
        return Err(format!("{} already exists", show(to)));
    }
    fs::rename(from, to).map_err(|e| at(from, e))
}

/// Remove a link, and only a link.
pub fn remove_link(path: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| at(path, e))?;
    if !meta.is_symlink() {
        return Err(format!("{} is not a link", show(path)));
    }
    fs::remove_file(path).map_err(|e| at(path, e))
}

/// Create a link. The system refuses if the name is taken.
pub fn make_link(source: &Path, link: &Path) -> Result<(), String> {
    std::os::unix::fs::symlink(source, link).map_err(|e| at(link, e))
}

/// Make a folder that will be used as `name`, and what is missing above it.
fn make_folder(dir: &Path, name: &Path) -> Result<(), String> {
    // ssh and gpg want their folders closed to others.
    let secret = name
        .components()
        .any(|c| c.as_os_str() == ".ssh" || c.as_os_str() == ".gnupg");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(if secret { 0o700 } else { 0o777 })
        .create(dir)
        .map_err(|e| at(dir, e))
}

/// Replace the link of a whole folder by a normal folder with these links in
/// it: (path below the folder, source). It is built next to the old link, so
/// that a failure on the way changes nothing.
pub fn unfold(folder: &Path, links: &[(PathBuf, PathBuf)]) -> Result<(), String> {
    let dir = folder.parent().ok_or("no parent folder")?;
    let fresh = dir.join(format!(".moy-fresh-{}", std::process::id()));
    if exists(&fresh) {
        return Err(format!("{} already exists", show(&fresh)));
    }
    let old = fs::read_link(folder).map_err(|e| at(folder, e))?;
    let build = || {
        make_folder(&fresh, folder)?;
        for (sub, source) in links {
            let link = fresh.join(sub);
            let above = link.parent().ok_or("no parent folder")?;
            make_folder(above, &folder.join(sub))?;
            make_link(source, &link)?;
        }
        remove_link(folder)?;
        fs::rename(&fresh, folder).map_err(|e| {
            let why = at(folder, e);
            match make_link(&old, folder) {
                Ok(()) => why,
                Err(e) => format!("{why}\nthe link is gone: {e}"),
            }
        })
    };
    let done = build();
    if done.is_err() && exists(&fresh) {
        // Only links and folders made just now.
        remove(&fresh)?;
    }
    done
}

/// Put a link at `link`. What is there now goes to `aside` first.
pub fn place(
    source: &Path,
    link: &Path,
    aside: Option<&Path>,
    undo: &mut Undo,
    make: &dyn Fn(&Path, &Path) -> Result<(), String>,
) -> Result<(), String> {
    let dir = link.parent().ok_or("no parent folder")?;
    if !exists(dir) {
        make_folder(dir, dir)?;
    }
    if let Some(aside) = aside {
        // Try a link next to it first: no rights or no space shows up here,
        // while nothing has been touched yet.
        let probe = dir.join(format!(".moy-probe-{}", std::process::id()));
        make(source, &probe)?;
        fs::remove_file(&probe).map_err(|e| at(&probe, e))?;

        move_to_free(link, aside)?;
        undo.moved = Some((aside.to_path_buf(), link.to_path_buf()));
    }
    make(source, link)
}

/// Wait until the disk really has this file or folder. Before that it may be
/// only in memory, and a power cut would lose it.
fn sync(path: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| at(path, e))?;
    if meta.is_dir() {
        for (_, path) in entries(path)? {
            sync(&path)?;
        }
    } else if !meta.is_file() {
        return Ok(());
    }
    let file = File::open(path).map_err(|e| at(path, e))?;
    sync_open(&file).map_err(|e| at(path, e))
}

unsafe extern "C" {
    safe fn fsync(file: std::ffi::c_int) -> std::ffi::c_int;
}

fn sync_open(file: &File) -> io::Result<()> {
    // ENODEV, EINVAL, ENOTTY, ENOTSUP, EOPNOTSUPP: this disk cannot do it.
    let cannot = |e: &io::Error| matches!(e.raw_os_error(), Some(19 | 22 | 25 | 45 | 102));
    let mut done = file.sync_all();
    // On macOS this also empties the memory of the disk itself, which some
    // disks, mostly in a network, cannot do. The older call is next best.
    if done.as_ref().is_err_and(cannot) {
        done = match fsync(file.as_raw_fd()) {
            0 => Ok(()),
            _ => Err(io::Error::last_os_error()),
        };
    }
    match done {
        Err(e) if cannot(&e) => Ok(()),
        done => done,
    }
}

/// The same for a copy and the folders above it up to `root`, which may be new
/// as well.
fn sync_copy(copy: &Path, root: &Path) -> Result<(), String> {
    sync(copy)?;
    let above = copy.ancestors().skip(1);
    for dir in above.take_while(|dir| dir.starts_with(root)) {
        let file = File::open(dir).map_err(|e| at(dir, e))?;
        sync_open(&file).map_err(|e| at(dir, e))?;
    }
    Ok(())
}

/// Replace something by a link to an identical copy. Returns the backup if it
/// had to be kept because the content changed in the meantime. `root` is the
/// dotfiles folder.
pub fn replace_same(
    root: &Path,
    source: &Path,
    link: &Path,
    undo: &mut Undo,
) -> Result<Option<PathBuf>, String> {
    // The original will be gone, so the copy has to be safe before.
    sync_copy(source, root)?;
    let aside = next_backup(link);
    place(source, link, Some(&aside), undo, &make_link)?;
    // The link is in place: from here on nothing needs to be taken back.
    undo.moved = None;
    undo.copied.clear();
    if same(source, &aside).unwrap_or(false) && remove(&aside).is_ok() {
        return Ok(None);
    }
    Ok(Some(aside))
}

/// Copy a file or folder to a free name. Rights are kept.
pub fn copy(from: &Path, to: &Path) -> Result<(), String> {
    if exists(to) {
        return Err(format!("{} already exists", show(to)));
    }
    let meta = fs::symlink_metadata(from).map_err(|e| at(from, e))?;
    if meta.is_dir() {
        fs::create_dir(to).map_err(|e| at(to, e))?;
        for (name, path) in entries(from)? {
            copy(&path, &to.join(name))?;
        }
        let rights = fs::Permissions::from_mode(meta.mode() & 0o7777);
        fs::set_permissions(to, rights).map_err(|e| at(to, e))
    } else if meta.is_file() {
        fs::copy(from, to).map(|_| ()).map_err(|e| at(from, e))
    } else {
        Err(format!("{} is not a file or folder", show(from)))
    }
}

/// A copy of `from` next to `to`, ready to take its place in one step.
fn fresh_copy(from: &Path, to: &Path) -> Result<PathBuf, String> {
    let dir = to.parent().ok_or("no parent folder")?;
    let fresh = dir.join(format!(".moy-fresh-{}", std::process::id()));
    if exists(&fresh) {
        return Err(format!("{} already exists", show(&fresh)));
    }
    let done = copy(from, &fresh).and_then(|()| match same(from, &fresh)? {
        true => sync(&fresh),
        false => Err("it changed while it was copied".into()),
    });
    if done.is_err() && exists(&fresh) {
        remove(&fresh)?;
    }
    done.map(|()| fresh)
}

/// Give a file of the package the version of the system. The old version goes
/// to the backup that is returned, next to the file in the system.
pub fn renew(source: &Path, target: &Path, undo: &mut Undo) -> Result<PathBuf, String> {
    let backup = next_backup(target);
    copy_in(source, &backup, undo)?;
    // The only copy of the old version soon.
    sync_copy(&backup, backup.parent().ok_or("no parent folder")?)?;
    let fresh = fresh_copy(target, source)?;
    let done = match same(source, &backup) {
        Ok(true) => fs::rename(&fresh, source).map_err(|e| at(source, e)),
        Ok(false) => Err("it changed while it was copied".into()),
        Err(why) => Err(why),
    };
    if done.is_err() {
        remove(&fresh)?;
    } else {
        undo.replaced = Some((backup.clone(), source.to_path_buf()));
    }
    done.map(|()| backup)
}

/// Copy to a free name, and remember it for undo.
pub fn copy_in(from: &Path, to: &Path, undo: &mut Undo) -> Result<(), String> {
    if exists(to) {
        return Err(format!("{} already exists", show(to)));
    }
    let dir = to.parent().ok_or("no parent folder")?;
    fs::create_dir_all(dir).map_err(|e| at(dir, e))?;
    let done = copy(from, to);
    if exists(to) {
        undo.copied.push(to.to_path_buf());
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_new_version_in_the_package_can_be_undone() {
        let dir = temp("renew");
        let (source, target) = (dir.join("source"), dir.join("target"));
        fs::write(&source, "old").unwrap();
        fs::write(&target, "newer").unwrap();
        let mut undo = Undo::default();
        let backup = renew(&source, &target, &mut undo).unwrap();
        assert_eq!(fs::read(&source).unwrap(), b"newer");
        assert_eq!(fs::read(&backup).unwrap(), b"old");

        assert_eq!(undo.run(), Ok(()));
        assert_eq!(fs::read(&source).unwrap(), b"old");
        assert_eq!(fs::read(&target).unwrap(), b"newer");
        assert_eq!(entries(&dir).unwrap().len(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_disk_without_a_full_sync_is_no_failure() {
        for path in ["/dev", "/dev/null"] {
            let file = File::open(path).unwrap();
            assert!(file.sync_all().is_err(), "{path}");
            assert!(sync_open(&file).is_ok(), "{path}");
        }
    }

    #[test]
    fn a_copy_that_cannot_be_synced_replaces_nothing() {
        let dir = temp("sync");
        let source = dir.join("repo/app/sub");
        let link = dir.join("link");
        for top in [&source, &link] {
            fs::create_dir_all(top).unwrap();
            fs::write(top.join("file"), "x").unwrap();
        }
        // Nobody may read it, so it cannot be synced either.
        let file = source.join("file");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
        let mut undo = Undo::default();
        assert!(replace_same(&dir, &source, &link, &mut undo).is_err());
        assert!(undo.moved.is_none() && newest_backup(&link).is_none());
        assert_eq!(fs::read(link.join("file")).unwrap(), b"x");

        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(replace_same(&dir, &source, &link, &mut undo), Ok(None));
        assert_eq!(fs::read_link(&link).unwrap(), source);
        assert!(newest_backup(&link).is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("moy-unit-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn failure_after_the_move_can_be_undone() {
        let dir = temp("undo");
        let (source, link) = (dir.join("source"), dir.join("file"));
        fs::write(&source, "new").unwrap();
        fs::write(&link, "old").unwrap();
        let aside = next_backup(&link);

        // The probe works, the real link does not.
        let calls = Cell::new(0);
        let make = |s: &Path, l: &Path| {
            calls.set(calls.get() + 1);
            if calls.get() == 2 {
                return Err("disk on fire".to_string());
            }
            make_link(s, l)
        };
        let mut undo = Undo::default();
        assert!(place(&source, &link, Some(&aside), &mut undo, &make).is_err());
        assert!(!exists(&link));
        assert_eq!(fs::read_to_string(&aside).unwrap(), "old");

        undo.run().unwrap();
        assert_eq!(fs::read_to_string(&link).unwrap(), "old");
        assert!(!exists(&aside));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failure_before_the_move_touches_nothing() {
        let dir = temp("probe");
        let link = dir.join("file");
        fs::write(&link, "old").unwrap();
        let mut undo = Undo::default();
        let make = |_: &Path, _: &Path| Err("no rights".to_string());
        let aside = next_backup(&link);
        assert!(place(&dir.join("s"), &link, Some(&aside), &mut undo, &make).is_err());
        assert_eq!(fs::read_to_string(&link).unwrap(), "old");
        assert!(undo.moved.is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn backups_are_counted_from_the_newest() {
        let dir = temp("backups");
        let file = dir.join(".zshrc");
        assert_eq!(newest_backup(&file), None);
        assert_eq!(next_backup(&file), dir.join(".zshrc.back"));
        for name in [
            ".zshrc.back",
            ".zshrc.back.3",
            ".zshrc.back.old",
            ".zshrc.backup",
        ] {
            fs::write(dir.join(name), "").unwrap();
        }
        assert_eq!(newest_backup(&file), Some(dir.join(".zshrc.back.3")));
        assert_eq!(next_backup(&file), dir.join(".zshrc.back.4"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn knows_backups() {
        for name in ["a.back", ".zshrc.back", "a.back.2"] {
            assert!(is_backup(name), "{name}");
        }
        for name in ["back", "a.2", "a.back.txt", "backup"] {
            assert!(!is_backup(name), "{name}");
        }
    }

    #[test]
    fn same_looks_at_content_and_not_at_dates() {
        let dir = temp("same");
        let (a, b) = (dir.join("a"), dir.join("b"));
        fs::write(&a, "x").unwrap();
        fs::write(&b, "x").unwrap();
        assert!(same(&a, &b).unwrap());
        fs::write(&b, "y").unwrap();
        assert!(!same(&a, &b).unwrap());
        fs::write(&b, "xx").unwrap();
        assert!(!same(&a, &b).unwrap());
        fs::remove_dir_all(dir).unwrap();
    }
}
