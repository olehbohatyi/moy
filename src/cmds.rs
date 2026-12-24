//! attach, detach, status, config.

use crate::cnfg;
use crate::disk::{self, Undo};
use crate::repo::{self, Link, Package, Repo, State};
use crate::term::{reason, Ui};
use crate::Outcome;
use std::fs;
use std::path::{Path, PathBuf};

/// How many files of one kind a question lists. --dry-run lists all.
const LISTED: usize = 20;

const HINT: &str = "run moy c in your dotfiles folder, or moy c [path]";
const NO_CHANGE: &str = "\nnothing changed yet";

struct Run<'a> {
    ui: &'a Ui,
    repo: Repo,
    width: usize,
    worst: Outcome,
}

// --------------------------------------------------------------------- help

pub fn help(ui: &Ui) -> Result<Outcome, String> {
    let repo = open(ui)?;
    ui.say(&format!(
        "stable: moy @ {}\n\
         folder: {}\n\
         \n\
         moy a [name] attach\n\
         moy d [name] detach\n\
         moy s [name] status\n\
         moy c [path] config\n\
         \n\
         moy a / d --dry-run",
        env!("CARGO_PKG_VERSION"),
        ui.show(&repo.root)
    ));
    Ok(Outcome::Good)
}

// ------------------------------------------------------------------- config

/// The configured folder. On the first run, offer ~/.dotfiles.
fn open(ui: &Ui) -> Result<Repo, String> {
    if let Some(repo) = Repo::configured(ui) {
        return Ok(repo);
    }
    let usual = ui.home.join(".dotfiles");
    if !usual.is_dir() {
        return Err(format!("there is no ~/.dotfiles\n{HINT}"));
    }
    if !ui.can_ask() {
        return Err(format!("moy has no config yet\n{HINT}"));
    }
    ui.say("config ~/.dotfiles?");
    if ui.ask(&["okay", "skip"], "skip") == "skip" {
        return Err(HINT.into());
    }
    configure(ui, Repo::choose(ui, &usual)?)?;
    ui.say("");
    Repo::configured(ui).ok_or_else(|| "moy has no config yet".into())
}

/// `moy c [path]`
pub fn config(ui: &Ui, path: Option<PathBuf>) -> Result<Outcome, String> {
    let given = path.is_some();
    let path = repo::expand(ui, &path.unwrap_or_else(|| ".".into()))?;
    if let Some(repo) = Repo::configured(ui) {
        ui.say(&format!("folder: {}", ui.show(&repo.root)));
        if given && path.canonicalize().ok() != Some(repo.root) {
            return Err("to use another folder, run moy d first".into());
        }
        return Ok(Outcome::Good);
    }

    let shown = ui.show(&path);
    if !disk::exists(&path) {
        if ui.dry {
            ui.say(&format!("make {shown}\n{NO_CHANGE}"));
            return Ok(Outcome::Good);
        }
        ui.say(&format!("create {shown}?"));
        if ui.ask(&["okay", "skip"], "skip") == "skip" {
            return Ok(Outcome::Left);
        }
        fs::create_dir_all(&path).map_err(|e| format!("{shown}: {}", reason(&e)))?;
    }
    let repo = Repo::choose(ui, &path)?;
    if !given && !ui.dry {
        ui.say(&format!("config {shown}?"));
        if ui.ask(&["okay", "skip"], "skip") == "skip" {
            return Ok(Outcome::Left);
        }
    }
    configure(ui, repo)
}

/// Make sure the package moy exists, and attach it. Its link is how moy finds
/// the folder from now on.
fn configure(ui: &Ui, repo: Repo) -> Result<Outcome, String> {
    let own = repo.link(ui, "moy", Path::new(repo::OWN));
    let file = own.source.join("moy.toml");
    let mut run = Run::new(ui, repo, &[Package::empty("moy")]);

    // Our own link, left from a folder that is gone.
    if let Ok(to) = fs::read_link(&own.target) {
        if !own.target.exists() && to.ends_with(Path::new("moy").join(repo::OWN)) && !ui.dry {
            disk::remove_link(&own.target)?;
        }
    }
    // A moy.toml that is only in the system moves into the package.
    if !own.source.exists() && matches!(run.repo.state(ui, &own), State::Folder) {
        check_can_take(ui, &own)?;
        run.take("moy", &own);
    } else {
        if !file.exists() {
            if ui.dry {
                run.plan("attach", "moy", &own);
                run.detail(&format!("make {}", ui.show(&file)));
                ui.say(NO_CHANGE);
                return Ok(run.worst);
            }
            fs::create_dir_all(&own.source)
                .and_then(|_| fs::write(&file, cnfg::DEFAULT))
                .map_err(|e| format!("{}: {}", ui.show(&file), reason(&e)))?;
        }
        let package = run.repo.package(ui, "moy")?;
        if !run.warn_stray(&package) {
            for link in &package.links {
                run.attach_link("moy", link);
            }
        }
    }
    if ui.dry {
        ui.say(NO_CHANGE);
    }
    Ok(run.worst)
}

// ------------------------------------------------------------------- status

pub fn status(ui: &Ui, name: Option<&str>) -> Result<Outcome, String> {
    let repo = open(ui)?;
    let skipped = repo.skipped()?;
    let packages = repo.packages(ui)?;
    let mut run = Run::new(ui, repo, &packages);
    let mut shown = false;
    for package in &packages {
        let matches = |l: &Link| match name {
            Some(n) => package.name.contains(n) || l.rel.to_string_lossy().contains(n),
            None => true,
        };
        let skip = skipped.contains(&package.name);
        for link in package.links.iter().filter(|l| matches(l)) {
            let state = run.repo.state(ui, link);
            // A skipped package is only worth a line while it is attached.
            if skip && !matches!(state, State::Attached { .. }) {
                continue;
            }
            run.row(&package.name, link, &state);
            shown = true;
        }
        if !skip && name.is_none_or(|n| package.name.contains(n)) {
            shown |= run.warn_stray(package);
        }
    }
    match name {
        Some(n) if !shown => return Err(format!("nothing found for {n}")),
        None => run.hint_if_empty(&packages),
        _ => {}
    }
    Ok(run.worst)
}

// ------------------------------------------------------------------- attach

pub fn attach_all(ui: &Ui) -> Result<Outcome, String> {
    let repo = open(ui)?;
    let skipped = repo.skipped()?;
    let mut packages = repo.packages(ui)?;
    packages.retain(|p| !skipped.contains(&p.name));
    let mut run = Run::new(ui, repo, &packages);

    // First look, then ask, then work.
    let mut open = Vec::new();
    let mut stuck = false;
    for package in &packages {
        if run.warn_stray(package) {
            stuck = true;
            continue;
        }
        for link in &package.links {
            let state = run.repo.state(ui, link);
            if !ui.dry {
                run.row(&package.name, link, &state);
            }
            match state {
                State::Attached { .. } => {}
                State::Blocked(_) => {
                    stuck = true;
                    if ui.dry {
                        run.row(&package.name, link, &state);
                    }
                }
                _ => open.push((package, link)),
            }
        }
    }
    run.hint_if_empty(&packages);
    if ui.dry {
        for (package, link) in &open {
            run.attach_link(&package.name, link);
        }
        ui.say(NO_CHANGE);
        return Ok(run.worst);
    }
    if open.is_empty() {
        return Ok(run.worst);
    }
    ui.say("\nattach all of them?");
    if ui.ask(&["okay", "skip"], "skip") == "skip" {
        return Ok(Outcome::Left);
    }
    // The conflicts seen so far may be solved now.
    run.worst = if stuck { Outcome::Left } else { Outcome::Good };
    for (package, link) in open {
        run.attach_link(&package.name, link);
    }
    Ok(run.worst)
}

pub fn attach_one(ui: &Ui, name: &str) -> Result<Outcome, String> {
    let repo = open(ui)?;
    let package = known(ui, &repo, name)?;
    if repo.skipped()?.iter().any(|s| s == name) {
        let os = std::env::consts::OS;
        return Err(format!("{name} is skipped on {os} in moy.toml"));
    }
    let mut run = Run::new(ui, repo, std::slice::from_ref(&package));
    if !run.warn_stray(&package) {
        for link in &package.links {
            run.attach_link(name, link);
        }
    }
    if ui.dry {
        ui.say(NO_CHANGE);
    }
    Ok(run.worst)
}

/// `moy a [name] [path]`
pub fn take_in(ui: &Ui, name: &str, path: &Path) -> Result<Outcome, String> {
    if !is_name(name) {
        return Err(format!("{name:?} cannot be a package name"));
    }
    let path = repo::expand(ui, path)?;
    let shown = ui.show(&path);
    let rel = ui
        .below_home(&path)
        .filter(|r| !r.as_os_str().is_empty())
        .ok_or_else(|| format!("{shown} is not inside your home folder"))?
        .to_path_buf();
    if repo::is_shared(&rel) {
        return Err(format!(
            "{shown} is shared by many programs, choose something inside it"
        ));
    }
    let point = repo::link_point(&rel);
    if point != rel {
        let whole = ui.show(&ui.home.join(&point));
        return Err(format!(
            "{whole} is attached as a whole, use: moy a {name} {whole}"
        ));
    }

    let repo = open(ui)?;
    if repo.root.join(name).is_dir() {
        if let Some(stray) = repo.package(ui, name)?.stray {
            return Err(format!(
                "{} is a link, the dotfiles folder holds only files",
                ui.show(&stray)
            ));
        }
    }
    let link = repo.link(ui, name, &rel);
    let state = repo.state(ui, &link);
    let in_package = disk::exists(&link.source);
    if !in_package {
        match &state {
            State::Detached => return Err(format!("{shown} does not exist")),
            State::Foreign(to) => {
                return Err(format!(
                    "{shown} is a link to {}, moy takes only files and folders",
                    ui.show(to)
                ))
            }
            State::Blocked(why) => return Err(format!("{shown}: {why}")),
            _ => check_can_take(ui, &link)?,
        }
    }
    let mut run = Run::new(ui, repo, &[Package::empty(name)]);
    if in_package {
        run.attach_link(name, &link);
    } else {
        run.take(name, &link);
    }
    if ui.dry {
        ui.say(NO_CHANGE);
    }
    Ok(run.worst)
}

/// Links, sockets and private keys do not belong into the dotfiles folder.
fn check_can_take(ui: &Ui, link: &Link) -> Result<(), String> {
    if let Some(odd) = disk::find(&link.target, &|_, m| !m.is_dir() && !m.is_file()) {
        return Err(format!(
            "{} is not a plain file, moy takes only files and folders",
            ui.show(&odd)
        ));
    }
    let private = disk::find(&link.target, &|path, meta| {
        meta.is_file()
            && path
                .strip_prefix(&ui.home)
                .is_ok_and(|rel| disk::is_private(rel, path))
    });
    match private {
        Some(key) => Err(format!(
            "{} is private, moy does not take it",
            ui.show(&key)
        )),
        None => Ok(()),
    }
}

// ------------------------------------------------------------------- detach

pub fn detach_all(ui: &Ui) -> Result<Outcome, String> {
    let repo = open(ui)?;
    // moy itself is last: its link remembers where the folder is.
    let packages = repo.packages(ui)?;
    let mut run = Run::new(ui, repo, &packages);
    let mut open = Vec::new();
    for package in &packages {
        for link in &package.links {
            let state = run.repo.state(ui, link);
            match state {
                State::Detached => continue,
                _ if is_identical(link, &state) => continue,
                State::Attached { own: true } => open.push((package, link)),
                _ => {}
            }
            if !ui.dry {
                run.row(&package.name, link, &state);
            }
        }
    }
    // Conflicts are not ours, so they do not count here.
    run.worst = Outcome::Good;
    if !ui.dry {
        ui.say("\ndetach all and moy?\nyour files are safe\nmoy will start anew");
        if ui.ask(&["okay", "skip"], "skip") == "skip" {
            return Ok(Outcome::Left);
        }
    }
    for (package, link) in open {
        run.detach_link(&package.name, link);
    }
    if ui.dry {
        ui.say(NO_CHANGE);
    }
    Ok(run.worst)
}

pub fn detach_one(ui: &Ui, name: &str) -> Result<Outcome, String> {
    let repo = open(ui)?;
    let package = known(ui, &repo, name)?;
    let mut run = Run::new(ui, repo, std::slice::from_ref(&package));
    for link in &package.links {
        run.detach_link(name, link);
    }
    if ui.dry {
        ui.say(NO_CHANGE);
    } else if name == "moy" && run.worst == Outcome::Good {
        ui.say("moy will start anew");
    }
    Ok(run.worst)
}

/// Not attached, but the same content is there. Nothing to decide: attach
/// replaces it by the link without a question.
fn is_identical(link: &Link, state: &State) -> bool {
    matches!(state, State::File | State::Folder)
        && disk::same(&link.source, &link.target).unwrap_or(false)
}

fn is_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains('/')
}

fn known(ui: &Ui, repo: &Repo, name: &str) -> Result<Package, String> {
    if is_name(name) && repo.root.join(name).is_dir() {
        return repo.package(ui, name);
    }
    Err(format!("no package {name} in {}", ui.show(&repo.root)))
}

// ------------------------------------------------------------- one at a time

impl<'a> Run<'a> {
    fn new(ui: &'a Ui, repo: Repo, packages: &[Package]) -> Run<'a> {
        let width = packages.iter().map(|p| p.name.chars().count()).max();
        Run {
            ui,
            repo,
            width: width.unwrap_or(0).max(3),
            worst: Outcome::Good,
        }
    }

    fn note(&mut self, outcome: Outcome) {
        self.worst = self.worst.max(outcome);
    }

    fn hint_if_empty(&self, packages: &[Package]) {
        if packages.iter().all(|p| p.name == "moy") {
            self.ui.say("no packages yet, add one: moy a zsh ~/.zshrc");
        }
    }

    fn row(&mut self, package: &str, link: &Link, state: &State) {
        let path = self.ui.show(&link.target);
        let (word, path) = match state {
            State::Detached => ("detached", path),
            State::Attached { .. } => ("attached", path),
            _ if is_identical(link, state) => ("detached", path),
            State::File | State::Folder => ("conflict", path),
            State::Foreign(to) => ("conflict", format!("{path} -> {}", self.ui.show(to))),
            State::Blocked(why) => ("conflict", format!("{path} ({why})")),
        };
        if word == "conflict" {
            self.note(Outcome::Left);
        }
        self.ui.row(self.width, package, word, &path);
    }

    /// Show the state as it is after the work.
    fn finish(&mut self, done: bool, package: &str, link: &Link) {
        if !done {
            self.note(Outcome::Failed);
        }
        let state = self.repo.state(self.ui, link);
        self.row(package, link, &state);
    }

    /// One line of a dry run.
    fn plan(&self, word: &str, package: &str, link: &Link) {
        let path = self.ui.show(&link.target);
        self.ui.row(self.width, package, word, &path);
    }

    /// More about the line of a dry run above, below its path.
    fn detail(&self, text: &str) {
        self.ui.say(&format!("{:1$}{text}", "", self.width + 12));
    }

    fn warn_stray(&mut self, package: &Package) -> bool {
        let Some(stray) = &package.stray else {
            return false;
        };
        self.ui.say(&format!(
            "{} cannot be attached, {} is a link, the dotfiles folder holds only files",
            package.name,
            self.ui.show(stray)
        ));
        self.note(Outcome::Left);
        true
    }

    /// Try; on failure report and ask: redo or undo.
    fn attempt(&self, what: &str, mut work: impl FnMut(&mut Undo) -> Result<(), String>) -> bool {
        loop {
            let mut undo = Undo::default();
            let Err(why) = work(&mut undo) else {
                return true;
            };
            self.ui.say(&format!("could not {what}\n{why}"));
            let answer = self.ui.ask(&["redo", "undo"], "undo");
            // Also before a redo, so that it starts from a clean state.
            if let Err(why) = undo.run() {
                self.ui.say(&format!("could not undo\n{why}"));
                if let Some((now, was)) = &undo.moved {
                    let (now, was) = (self.ui.show(now), self.ui.show(was));
                    self.ui.say(&format!("your {was} is safe as {now}"));
                }
                return false;
            }
            if answer == "undo" {
                return false;
            }
        }
    }

    fn say_kept(&self, kept: Option<&Path>) {
        if let Some(kept) = kept {
            self.ui
                .say(&format!("the old one is {}", self.ui.show(kept)));
        }
    }

    /// Move something from the system into the package and link it.
    fn take(&mut self, package: &str, link: &Link) {
        let ui = self.ui;
        if ui.dry {
            self.plan("attach", package, link);
            return self.detail(&format!("take into {}", ui.show(&link.source)));
        }
        // Copy, compare, and only then replace the original by a link.
        let mut kept = None;
        let done = self.attempt(&format!("take {}", ui.show(&link.target)), |undo| {
            disk::copy_in(&link.target, &link.source, undo)?;
            if !disk::same(&link.target, &link.source)? {
                return Err("it changed while it was copied".into());
            }
            kept = disk::replace_same(&link.source, &link.target, undo)?;
            Ok(())
        });
        self.finish(done, package, link);
        self.say_kept(kept.as_deref());
        if done && disk::exists(&link.source.join(".git")) {
            ui.say(&format!(
                "{} has its own .git, an outer git repository will not store its files",
                ui.show(&link.source)
            ));
        }
    }

    fn attach_link(&mut self, package: &str, link: &Link) {
        let ui = self.ui;
        let state = self.repo.state(ui, link);
        let what = format!("attach {}", ui.show(&link.target));
        match &state {
            State::Attached { .. } | State::Blocked(_) => self.row(package, link, &state),
            State::Detached => {
                if ui.dry {
                    return self.plan("attach", package, link);
                }
                let done = self.attempt(&what, |undo| {
                    disk::place(&link.source, &link.target, None, undo, &disk::make_link)
                });
                self.finish(done, package, link);
            }
            _ if is_identical(link, &state) => {
                if ui.dry {
                    return self.plan("attach", package, link);
                }
                let mut kept = None;
                let done = self.attempt(&what, |undo| {
                    kept = disk::replace_same(&link.source, &link.target, undo)?;
                    Ok(())
                });
                self.finish(done, package, link);
                self.say_kept(kept.as_deref());
            }
            _ => self.solve_conflict(package, link, &state),
        }
    }

    fn solve_conflict(&mut self, package: &str, link: &Link, state: &State) {
        let ui = self.ui;
        let path = ui.show(&link.target);
        let mut extra = Vec::new();
        let mut about = Vec::new();
        if matches!(state, State::Folder) && link.source.is_dir() {
            match disk::diff(&link.target, &link.source, &link.rel) {
                Ok(diff) => {
                    about = self.describe(&diff);
                    extra = diff.extra;
                }
                Err(why) => about.push(format!("cannot compare, {why}")),
            }
        }
        let mut words = vec!["back"];
        if !extra.is_empty() {
            words.push("take");
        }
        words.push("skip");

        if ui.dry {
            match state {
                State::Foreign(to) => {
                    let path = format!("{path} -> {}", ui.show(to));
                    ui.row(self.width, package, "choose", &path);
                }
                _ => self.plan("choose", package, link),
            }
            about.iter().for_each(|line| self.detail(line));
            self.detail(&words.join(" / "));
            return self.note(Outcome::Left);
        }

        ui.say("");
        match state {
            State::Foreign(to) => ui.say(&format!("{path} is a link to {}", ui.show(to))),
            _ => ui.say(&format!("{path} already exists")),
        }
        about.iter().for_each(|line| ui.say(line));
        let answer = ui.ask(&words, "skip");
        if answer == "skip" {
            return self.finish(true, package, link);
        }
        let aside = disk::next_backup(&link.target);
        let done = self.attempt(&format!("attach {path}"), |undo| {
            if answer == "take" {
                for sub in &extra {
                    disk::copy_in(&link.target.join(sub), &link.source.join(sub), undo)?;
                }
            }
            disk::place(
                &link.source,
                &link.target,
                Some(&aside),
                undo,
                &disk::make_link,
            )
        });
        self.finish(done, package, link);
        self.say_kept(done.then_some(&*aside));
    }

    /// same, diff, here, stay
    fn describe(&self, diff: &disk::Diff) -> Vec<String> {
        let mut lines = Vec::new();
        match diff.same {
            0 => {}
            1 => lines.push("same   1 file".into()),
            n => lines.push(format!("same   {n} files")),
        }
        let limit = if self.ui.dry { usize::MAX } else { LISTED };
        let mut list = |word: &str, names: Vec<String>| {
            for (i, name) in names.iter().take(limit).enumerate() {
                lines.push(format!("{:4}   {name}", if i == 0 { word } else { "" }));
            }
            if names.len() > limit {
                let more = names.len() - limit;
                lines.push(format!("       and {more} more, see --dry-run"));
            }
        };
        let plain = |paths: &[PathBuf]| paths.iter().map(|p| p.display().to_string()).collect();
        list("diff", plain(&diff.differs));
        list("here", plain(&diff.extra));
        let stays = diff.stays.iter();
        list(
            "stay",
            stays
                .map(|(p, why)| format!("{} ({why})", p.display()))
                .collect(),
        );
        lines
    }

    fn detach_link(&mut self, package: &str, link: &Link) {
        let ui = self.ui;
        let state = self.repo.state(ui, link);
        let path = ui.show(&link.target);
        let was_attached = match &state {
            State::Attached { own: true } => {
                if ui.dry {
                    self.plan("detach", package, link);
                } else if !self.attempt(&format!("detach {path}"), |_| {
                    disk::remove_link(&link.target)
                }) {
                    return self.finish(false, package, link);
                }
                true
            }
            State::Detached => false,
            // Nothing to detach, and no free place for a backup.
            _ if is_identical(link, &state) => {
                if !ui.dry {
                    self.finish(true, package, link);
                }
                return;
            }
            _ => {
                self.row(package, link, &state);
                self.note(Outcome::Left);
                return ui.say("left alone, moy did not attach it");
            }
        };

        let Some(backup) = disk::newest_backup(&link.target) else {
            if !ui.dry {
                self.finish(true, package, link);
            }
            return;
        };
        let shown = ui.show(&backup);
        if ui.dry {
            ui.row(self.width, package, "choose", &shown);
            return self.detail("undo / skip");
        }
        ui.say(&format!("\n{shown} exists"));
        if ui.ask(&["undo", "skip"], "skip") == "skip" {
            return self.finish(true, package, link);
        }
        let done = self.attempt(&format!("bring back {shown}"), |undo| {
            if was_attached {
                undo.unlinked = Some((link.source.clone(), link.target.clone()));
            }
            disk::move_to_free(&backup, &link.target)
        });
        if done {
            // Not a conflict: this is what was asked for.
            self.ui.row(self.width, package, "detached", &path);
        } else {
            self.finish(false, package, link);
        }
    }
}
