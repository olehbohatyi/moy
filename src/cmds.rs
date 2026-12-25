//! attach, detach, status, config.

use crate::Outcome;
use crate::cnfg;
use crate::diff;
use crate::disk::{self, Undo};
use crate::repo::{self, Link, Package, Repo, State};
use crate::rule;
use crate::term::{self, Ui, plain, reason};
use crate::text;
use std::fs;
use std::path::{Path, PathBuf};

/// How many files of one kind a question lists. --dry-run lists all.
const LISTED: usize = 20;

/// How many new files and folders of one folder `moy s` names.
const NAMED: usize = 3;

const USUAL: &str = ".dotfiles";

struct Run<'a> {
    ui: &'a Ui,
    repo: Repo,
    width: usize,
    worst: Outcome,
}

// --------------------------------------------------------------------- help

/// Alone, `moy` also offers ~/.dotfiles on the first run. `--help` never asks.
pub fn help(ui: &Ui, offers: bool) -> Result<Outcome, String> {
    let (repo, outcome) = match Repo::configured(ui) {
        None if offers => offer(ui)?,
        found => (found, Outcome::Good),
    };
    let folder = repo.map_or("not set yet".into(), |repo| ui.show(&repo.root));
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
        folder
    ));
    Ok(outcome)
}

// ------------------------------------------------------------------- config

/// Work with the configured folder. On the first run, offer ~/.dotfiles, and
/// what was left alone there counts for the whole run.
fn open(ui: &Ui, work: impl FnOnce(Repo) -> Result<Outcome, String>) -> Result<Outcome, String> {
    if let Some(repo) = Repo::configured(ui) {
        return work(repo);
    }
    if !ui.home.join(USUAL).is_dir() {
        return Err(format!("{}\n{}", text::NO_USUAL, text::START));
    }
    // The hint also tells `each` that there is no use in the next path.
    let (repo, outcome) = offer(ui).map_err(|why| format!("{why}\n{}", text::START))?;
    let none = format!("{}\n{}", text::NO_CONFIG, text::START);
    match repo {
        Some(repo) => Ok(work(repo)?.max(outcome)),
        // Answered with `skip`: that is no error.
        None if outcome == Outcome::Left => {
            term::err(&none);
            Ok(outcome)
        }
        None => Err(none),
    }
}

/// Ask to use ~/.dotfiles. No folder if it is not there, or not wanted.
fn offer(ui: &Ui) -> Result<(Option<Repo>, Outcome), String> {
    let usual = ui.home.join(USUAL);
    if !usual.is_dir() || !ui.can_ask() {
        return Ok((None, Outcome::Good));
    }
    ui.say(text::CONFIG_USUAL);
    if ui.ask(&["okay", "skip"], "skip") == "skip" {
        return Ok((None, Outcome::Left));
    }
    let outcome = configure(ui, Repo::choose(ui, &usual)?)?;
    ui.say("");
    // Still no folder if another moy.toml is in the way and stays.
    Ok((Repo::configured(ui), outcome))
}

/// Without a config there is nothing to detach, so nothing is offered either.
fn configured(ui: &Ui) -> Result<Repo, String> {
    Repo::configured(ui).ok_or(format!("{}\n{}", text::NO_CONFIG, text::START))
}

/// `moy c [path]`
pub fn config(ui: &Ui, path: Option<PathBuf>) -> Result<Outcome, String> {
    let given = path.is_some();
    let path = repo::expand(ui, &path.unwrap_or_else(|| ".".into()))?;
    if let Some(repo) = Repo::configured(ui) {
        ui.say(&format!("folder: {}", ui.show(&repo.root)));
        if given && path.canonicalize().ok() != Some(repo.root) {
            return Err(text::DETACH_FIRST.into());
        }
        return Ok(Outcome::Good);
    }

    let shown = ui.show(&path);
    if !disk::exists(&path) {
        if ui.dry {
            ui.say(&format!("make {shown}\n\n{}", text::NO_CHANGE));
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
    let file = repo.own_folder().join(repo::TOML);
    let own = repo.link(ui, "moy", &Path::new(repo::OWN).join(repo::TOML));
    let mut run = Run::new(ui, repo, &[Package::empty("moy")]);

    // Our own link, left from a folder that is gone.
    for rel in [
        Path::new(repo::OWN).to_path_buf(),
        Path::new(repo::OWN).join(repo::TOML),
    ] {
        let left = ui.home.join(&rel);
        if let Ok(to) = fs::read_link(&left)
            && !left.exists()
            && to.ends_with(Path::new("moy").join(&rel))
            && !ui.dry
        {
            disk::remove_link(&left)?;
        }
    }
    // A moy.toml that is only in the system moves into the package.
    let there = run.repo.state(ui, &own);
    if !own.source.exists() && matches!(there, State::File) {
        check_can_take(ui, &own)?;
        run.take("moy", &own);
    } else {
        if !file.exists() {
            if ui.dry {
                run.plan("attach", "moy", &own);
                run.detail(&format!("make {}", ui.show(&file)));
                ui.say(&format!("\n{}", text::NO_CHANGE));
                return Ok(run.worst);
            }
            fs::create_dir_all(run.repo.own_folder())
                .and_then(|_| fs::write(&file, cnfg::DEFAULT))
                .map_err(|e| format!("{}: {}", ui.show(&file), reason(&e)))?;
        }
        let package = run.repo.package(ui, "moy")?;
        if !run.warn_bad(&package) {
            for link in &package.links {
                run.attach_listed("moy", link);
            }
        }
    }
    if ui.dry {
        ui.say(&format!("\n{}", text::NO_CHANGE));
    }
    Ok(run.worst)
}

// ------------------------------------------------------------------- status

pub fn status(ui: &Ui, name: Option<&str>) -> Result<Outcome, String> {
    open(ui, |repo| status_of(ui, repo, name))
}

fn status_of(ui: &Ui, repo: Repo, name: Option<&str>) -> Result<Outcome, String> {
    let skipped = repo.skipped()?;
    let packages = repo.packages(ui)?;
    let mut run = Run::new(ui, repo, &packages);
    let mut shown = Vec::new();
    // In any case, like the names of packages in the other commands.
    let wanted = name.unwrap_or_default().to_lowercase();
    let has_name = |text: &str| text.to_lowercase().contains(&wanted);
    for package in &packages {
        let matches = |l: &Link| has_name(&package.name) || has_name(&l.rel.to_string_lossy());
        let skip = skipped.contains(&package.name);
        let mut rows = Vec::new();
        for link in package.links.iter().filter(|l| matches(l)) {
            let state = run.repo.state(ui, link);
            // A skipped package or an ignored file is only worth a line while
            // it is attached.
            let quiet = skip || link.ignored;
            if !quiet || is_linked(&state) {
                rows.push((link, state));
            }
        }
        let bad = !skip && package.bad.is_some() && has_name(&package.name);
        if bad || !rows.is_empty() {
            shown.push((package, rows, bad));
        }
    }
    run.fit(shown.iter().map(|(package, _, _)| &*package.name));
    for (package, rows, bad) in &shown {
        run.rows(&package.name, rows);
        if *bad {
            run.warn_bad(package);
        }
    }
    match name {
        Some(n) if shown.is_empty() => return Err(format!("nothing found for {}", plain(n))),
        None => run.hint_if_empty(&packages),
        _ => {}
    }
    let rows = shown.iter().flat_map(|(_, rows, _)| rows);
    let links = rows.map(|(link, _)| *link);
    let links: Vec<&Link> = links.filter(|l| disk::exists(&l.source)).collect();
    let news = run.repo.news(ui, &packages, &links);
    for (i, (folder, names)) in news.into_iter().enumerate() {
        let few: Vec<String> = names.iter().take(NAMED).map(|n| plain(n)).collect();
        let mut what = few.join(", ");
        if names.len() > NAMED {
            what += &format!(", {} more", names.len() - NAMED);
        }
        let space = if i == 0 { "\n" } else { "" };
        let folder = ui.show(&ui.home.join(folder));
        ui.say(&format!("{space}found new in {folder}: {what}"));
    }
    Ok(run.worst)
}

// ------------------------------------------------------------------- attach

pub fn attach_all(ui: &Ui) -> Result<Outcome, String> {
    open(ui, |repo| attach_packages(ui, repo))
}

fn attach_packages(ui: &Ui, repo: Repo) -> Result<Outcome, String> {
    let skipped = repo.skipped()?;
    let mut packages = repo.packages(ui)?;
    let mut dead = Vec::new();
    for package in &mut packages {
        let skip = skipped.contains(&package.name);
        repo.unwanted(ui, package, skip, &mut dead);
    }
    packages.retain(|p| !skipped.contains(&p.name) || !p.links.is_empty());
    let mut run = Run::new(ui, repo, &packages);

    // First look, then ask, then work.
    let mut open = Vec::new();
    let mut blocked = Vec::new();
    let mut folded = Vec::new();
    let mut stuck = false;
    let mut shown = Vec::new();
    for package in &packages {
        if run.warn_bad(package) {
            stuck = true;
            continue;
        }
        let states = package.links.iter().map(|l| (l, run.repo.state(ui, l)));
        let listed = states.filter(|(link, state)| !is_left(link, state));
        shown.push((package, listed.collect::<Vec<_>>()));
    }
    if !ui.dry {
        let names = shown.iter().filter(|(_, rows)| !rows.is_empty());
        run.fit(names.map(|(package, _)| &*package.name));
        for (package, rows) in &shown {
            run.rows(&package.name, rows);
        }
    }
    for (package, rows) in shown {
        for (link, state) in rows {
            match state {
                State::Attached { .. } => {}
                _ if link.ignored && !matches!(state, State::Orphaned(_) | State::Moved(_)) => {}
                State::Blocked(_) => blocked.push((package, link)),
                _ => {
                    if let State::Folded(folder) = state {
                        folded.push(folder);
                    }
                    open.push((package, link));
                }
            }
        }
    }
    run.hint_if_empty(&packages);
    if ui.dry {
        let names = open.iter().chain(&blocked);
        run.fit(names.map(|(package, _)| &*package.name));
        for (package, link) in &open {
            run.attach_link(&package.name, link);
        }
        for (package, link) in &blocked {
            // Free as soon as the folder link above it becomes a folder.
            let free = folded.iter().any(|folder| {
                let sub = link.rel.strip_prefix(&folder.rel);
                sub.is_ok_and(|sub| !disk::exists(&folder.source.join(sub)))
            });
            if free {
                run.plan("attach", &package.name, link);
            } else {
                let state = run.repo.state(ui, link);
                run.row(&package.name, link, &state);
            }
        }
        ui.say(&format!("\n{}", text::NO_CHANGE));
        return Ok(run.worst);
    }
    if open.is_empty() {
        return Ok(run.worst);
    }
    ui.say(&format!("\n{}", text::ATTACH_ALL));
    if ui.ask(&["okay", "skip"], "skip") == "skip" {
        return Ok(Outcome::Left);
    }
    // The conflicts seen so far may be solved now.
    run.worst = if stuck { Outcome::Left } else { Outcome::Good };
    for (package, link) in open {
        run.attach_link(&package.name, link);
    }
    // A folder link of another package may have been in the way until now.
    for (package, link) in blocked {
        match run.repo.state(ui, link) {
            State::Blocked(_) => run.note(Outcome::Left),
            _ => run.attach_link(&package.name, link),
        }
    }
    Ok(run.worst)
}

pub fn attach_one(ui: &Ui, name: &str) -> Result<Outcome, String> {
    open(ui, |repo| attach_package(ui, repo, name))
}

fn attach_package(ui: &Ui, repo: Repo, name: &str) -> Result<Outcome, String> {
    let name = &*repo.real_name(name);
    let mut package = known(ui, &repo, name)?;
    repo.unwanted(ui, &mut package, false, &mut Vec::new());
    if repo.skipped()?.iter().any(|s| s == name) {
        let os = std::env::consts::OS;
        return Err(format!("{name} is skipped on {os} in moy.toml"));
    }
    let mut run = Run::new(ui, repo, std::slice::from_ref(&package));
    if !run.warn_bad(&package) {
        if run.all_left(&package) {
            ui.say(text::NO_LINKS);
        }
        for link in &package.links {
            run.attach_listed(name, link);
        }
    }
    if ui.dry {
        ui.say(&format!("\n{}", text::NO_CHANGE));
    }
    Ok(run.worst)
}

/// `moy a [name] [path]` or `moy d [name] [path]` for every path: the shell
/// makes many of `~/.config/nvim/*.lua`. A path that fails does not stop the
/// others.
pub fn each(
    ui: &Ui,
    name: &str,
    paths: &[PathBuf],
    work: fn(&Ui, &str, &Path) -> Result<Outcome, String>,
) -> Result<Outcome, String> {
    let mut worst = Outcome::Good;
    let mut done = false;
    let first_run = Repo::configured(ui).is_none();
    for path in paths {
        match work(ui, name, path) {
            // The first run is not wanted: do not ask again for each path.
            Ok(Outcome::Left) if first_run && Repo::configured(ui).is_none() => {
                return Ok(worst.max(Outcome::Left));
            }
            Ok(outcome) => {
                worst = worst.max(outcome);
                done = true;
            }
            // Without a config each path would ask again, or fail the same way.
            Err(why) if paths.len() == 1 || why.ends_with(text::START) => return Err(why),
            Err(why) => {
                term::err(&why);
                worst = Outcome::Failed;
            }
        }
    }
    if ui.dry && done {
        ui.say(&format!("\n{}", text::NO_CHANGE));
    }
    Ok(worst)
}

/// One path of `moy a [name] [path]`.
pub fn take_in(ui: &Ui, name: &str, path: &Path) -> Result<Outcome, String> {
    if !is_name(name) {
        return Err(format!("{name:?} cannot be a package name"));
    }
    let path = repo::expand(ui, path)?;
    let rel =
        repo::below_home(ui, &path).ok_or_else(|| format!("{} is not below ~", ui.show(&path)))?;
    if rel.as_os_str().is_empty() {
        return Err(format!("~ is your home folder\n{}", text::PART));
    }
    let shown = ui.show(&ui.home.join(&rel));
    if repo::is_shared(&rel) {
        return Err(format!("{shown} is shared\n{}", text::PART));
    }

    open(ui, |repo| take_path(ui, repo, name, &rel))
}

/// `rel` is the path below the home folder.
fn take_path(ui: &Ui, repo: Repo, name: &str, rel: &Path) -> Result<Outcome, String> {
    let name = &*repo.real_name(name);
    // What the package has already counts, also if the system has it in another
    // case or not at all.
    let rel = disk::real_names(&repo.root.join(name), rel);
    let shown = ui.show(&ui.home.join(&rel));
    let mut package = Package::empty(name);
    if repo.root.join(name).is_dir() {
        package = repo.package(ui, name)?;
        if let Some(why) = package.bad {
            return Err(why);
        }
    }
    let link = repo.link(ui, name, &rel);
    let state = repo.state(ui, &link);
    let in_package = disk::exists(&link.source);
    let file = rel.file_name().unwrap_or_default();
    if rule::is_rules(file) {
        return Err(format!("{shown}\n{}", text::RULES));
    }
    let folder = link.source.is_dir() || matches!(state, State::Folder);
    let ask = if folder { rel.join("") } else { rel.clone() };
    if package.rules.ignored(&ask) {
        return Err(format!("{shown} is in {} of {}", rule::NAME, plain(name)));
    }
    if folder {
        repo.unwanted(ui, &mut package, false, &mut Vec::new());
        return take_folder(ui, repo, package, &link, &state);
    }
    if !in_package {
        match &state {
            State::Detached => return Err(format!("{shown} does not exist")),
            State::Foreign(to) | State::Orphaned(to) => {
                return Err(format!(
                    "{shown} is a link to {}\n{}",
                    ui.show(to),
                    text::NO_FILE
                ));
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
    Ok(run.worst)
}

/// Move the files directly in a folder into the package, one by one. Folders
/// inside are only counted: the user names them to add them. The folder stays,
/// and so does what is in .moyignore, links and a nested .git.
fn take_folder(
    ui: &Ui,
    repo: Repo,
    package: Package,
    folder: &Link,
    state: &State,
) -> Result<Outcome, String> {
    let shown = ui.show(&folder.target);
    match state {
        State::Foreign(to) => return Err(format!("{shown} is a link to {}", ui.show(to))),
        State::Blocked(why) => return Err(format!("{shown}: {why}")),
        _ => {}
    }
    let name = &*package.name;
    let mut known = package.links;
    known.retain(|l| l.rel.starts_with(&folder.rel) && !is_left(l, &repo.state(ui, l)));
    let mut news = disk::News::default();
    if matches!(state, State::Folder) {
        let ignored = |sub: &Path| package.rules.ignored(&folder.rel.join(sub));
        news = disk::news(&folder.target, &folder.source, &ignored)?;
    }

    let mut run = Run::new(ui, repo, &[Package::empty(name)]);
    if known.is_empty() && news.extra.is_empty() {
        run.describe(&news).iter().for_each(|line| ui.say(line));
        if let Some((inner, _)) = news.skips.first() {
            let inner = ui.show(&folder.target.join(inner));
            return Err(format!(
                "{shown} has only folders\nmoy a {} {inner}",
                plain(name)
            ));
        }
        return Err(format!("{shown} has no files to take"));
    }
    if !news.extra.is_empty() && !ui.dry {
        ui.say(&shown);
        run.describe(&news).iter().for_each(|line| ui.say(line));
        let files = count(news.extra.len(), "file");
        ui.say(&format!("take {files} into {}?", ui.show(&folder.source)));
        if ui.ask(&["okay", "skip"], "skip") == "skip" {
            return Ok(Outcome::Left);
        }
    } else if !news.skips.is_empty() && !ui.dry {
        ui.say(&shown);
        run.describe(&news).iter().for_each(|line| ui.say(line));
    }
    for link in &known {
        run.attach_listed(name, link);
    }
    for sub in std::mem::take(&mut news.extra) {
        let link = run.repo.link(ui, name, &folder.rel.join(sub));
        if ui.dry {
            run.plan("attach", name, &link);
        } else {
            run.take(name, &link);
        }
    }
    if ui.dry {
        run.describe(&news).iter().for_each(|line| run.detail(line));
    }
    Ok(run.worst)
}

/// Links and sockets do not belong into the dotfiles folder.
fn check_can_take(ui: &Ui, link: &Link) -> Result<(), String> {
    if !link.target.is_file() {
        return Err(format!(
            "{} is not a plain file\n{}",
            ui.show(&link.target),
            text::NO_FILE
        ));
    }
    Ok(())
}

// ------------------------------------------------------------------- detach

pub fn detach_all(ui: &Ui) -> Result<Outcome, String> {
    let repo = configured(ui)?;
    // moy itself is last: its link remembers where the folder is.
    let packages: Vec<Package> = repo
        .packages(ui)?
        .into_iter()
        .map(|p| repo.placed(ui, p))
        .collect();
    let mut run = Run::new(ui, repo, &packages);
    let mut open: Vec<(&Package, &Link)> = Vec::new();
    let mut shown = Vec::new();
    let mut bad = false;
    for package in &packages {
        // moy does not know all of its links, so some may stay. And so does moy,
        // which is last: it is needed to detach them later.
        if let Some(why) = &package.bad {
            ui.say(&format!("cannot detach {}\n{why}", plain(&package.name)));
            bad = true;
        }
        for link in &package.links {
            let state = run.repo.state(ui, link);
            match state {
                State::Detached => continue,
                // One dead folder link may be in the way of two packages.
                State::Orphaned(_) if open.iter().any(|(_, l)| l.target == link.target) => continue,
                _ if is_left(link, &state) || is_identical(link, &state) => continue,
                _ if bad && package.name == "moy" => {}
                State::Attached { own: true } | State::Orphaned(_) | State::Moved(_) => {
                    open.push((package, link))
                }
                // Only shown, and a dry run does not even do that.
                _ if ui.dry => continue,
                _ => {}
            }
            shown.push((package, link, state));
        }
    }
    run.fit(shown.iter().map(|(package, _, _)| &*package.name));
    if !ui.dry {
        for (package, link, state) in &shown {
            run.row(&package.name, link, state);
        }
    }
    // Conflicts are not ours, so they do not count here.
    run.worst = if bad { Outcome::Left } else { Outcome::Good };
    if !ui.dry {
        let lines: &[_] = match bad {
            true => &[text::DETACH_REST, text::FILES_SAFE],
            false => &[text::DETACH_ALL, text::FILES_SAFE, text::START_ANEW],
        };
        ui.say("");
        lines.iter().for_each(|line| ui.say(line));
        if ui.ask(&["okay", "skip"], "skip") == "skip" {
            return Ok(Outcome::Left);
        }
    }
    for (package, link) in open {
        run.detach_link(&package.name, link);
    }
    if ui.dry {
        ui.say(&format!("\n{}", text::NO_CHANGE));
    }
    Ok(run.worst)
}

pub fn detach_one(ui: &Ui, name: &str) -> Result<Outcome, String> {
    let repo = configured(ui)?;
    let name = &*repo.real_name(name);
    let package = repo.placed(ui, known(ui, &repo, name)?);
    let mut run = Run::new(ui, repo, std::slice::from_ref(&package));
    if let Some(why) = &package.bad {
        // There may be a link in the place of a file that was attached.
        ui.say(why);
    } else if run.all_left(&package) {
        ui.say(text::NO_ATTACHED);
    }
    for link in &package.links {
        if !is_left(link, &run.repo.state(ui, link)) {
            run.detach_link(name, link);
        }
    }
    if ui.dry {
        ui.say(&format!("\n{}", text::NO_CHANGE));
    } else if name == "moy" && run.worst == Outcome::Good {
        ui.say(text::START_ANEW);
    }
    if package.bad.is_some() {
        run.note(Outcome::Left);
    }
    Ok(run.worst)
}

/// One path of `moy d [name] [path]`.
pub fn detach_file(ui: &Ui, name: &str, path: &Path) -> Result<Outcome, String> {
    let repo = configured(ui)?;
    let name = &*repo.real_name(name);
    let package = known(ui, &repo, name)?;
    let path = repo::expand(ui, path)?;
    let missing = || format!("{} is not in the package {}", ui.show(&path), plain(name));
    let rel = repo::below_home(ui, &path).ok_or_else(missing)?;
    let rel = &*disk::real_names(&repo.root.join(name), &rel);
    let shown = ui.show(&ui.home.join(rel));
    let link = repo.link(ui, name, rel);
    let state = repo.state(ui, &link);
    let there = disk::exists(&link.source)
        || matches!(&state, State::Orphaned(source) if *source == link.source);
    if rel.as_os_str().is_empty() || !there {
        return Err(missing());
    }
    if let State::Folded(folder) = state {
        return Err(format!("{} is linked as a whole", ui.show(&folder.target)));
    }
    if link.source.is_dir() {
        return Err(format!("{shown} is a folder\n{}", text::FILE_OF));
    }
    let mut run = Run::new(ui, repo, std::slice::from_ref(&package));
    run.detach_link(name, &link);
    let own = name == "moy" && Path::new(repo::OWN).join(repo::TOML).starts_with(rel);
    if !ui.dry && own && run.worst == Outcome::Good {
        ui.say(text::START_ANEW);
    }
    Ok(run.worst)
}

/// In .moyignore and not attached: moy does nothing with it and does not show
/// it.
fn is_left(link: &Link, state: &State) -> bool {
    link.ignored && !is_linked(state)
}

/// There is a link of ours, also an old folder link or a dead one.
fn is_linked(state: &State) -> bool {
    matches!(
        state,
        State::Attached { .. } | State::Folded(_) | State::Orphaned(_) | State::Moved(_)
    )
}

/// Not attached, but the same content is there. Nothing to decide: attach
/// replaces it by the link without a question.
fn is_identical(link: &Link, state: &State) -> bool {
    matches!(state, State::File) && disk::same(&link.source, &link.target).unwrap_or(false)
}

/// `1 file`, `2 files`
fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

fn is_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains('/')
}

fn known(ui: &Ui, repo: &Repo, name: &str) -> Result<Package, String> {
    if is_name(name)
        && let Some(package) = repo.named(ui, name)?
    {
        return Ok(package);
    }
    Err(format!(
        "no package {} in {}",
        plain(name),
        ui.show(&repo.root)
    ))
}

// ------------------------------------------------------------- one at a time

impl<'a> Run<'a> {
    fn new(ui: &'a Ui, repo: Repo, packages: &[Package]) -> Run<'a> {
        let width = packages
            .iter()
            .map(|p| plain(&p.name).chars().count())
            .max();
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
            self.ui.say(text::NO_PACKAGE);
            self.ui.say(text::ADD);
        }
    }

    fn row(&mut self, package: &str, link: &Link, state: &State) {
        let path = self.ui.show(&link.target);
        let (word, path) = match state {
            State::Detached => ("detached", path),
            State::Attached { .. } => ("attached", path),
            _ if is_identical(link, state) => ("detached", path),
            State::Folded(folder) => {
                let folder = self.ui.show(&folder.target);
                ("detached", format!("{path} (old folder link {folder})"))
            }
            State::Orphaned(_) | State::Moved(_) => ("orphaned", path),
            State::File | State::Folder => ("conflict", path),
            State::Foreign(to) => ("conflict", format!("{path} -> {}", self.ui.show(to))),
            State::Blocked(why) => ("conflict", format!("{path} ({why})")),
        };
        if word == "conflict" {
            self.note(Outcome::Left);
        }
        self.ui.row(self.width, package, word, &path);
    }

    /// The rows of one package. An old folder link is one row, not one for each
    /// file in it.
    fn rows(&mut self, package: &str, rows: &[(&Link, State)]) {
        let mut done: Vec<&Path> = Vec::new();
        for (link, state) in rows {
            let State::Folded(folder) = state else {
                self.row(package, link, state);
                continue;
            };
            if done.contains(&&*folder.rel) {
                continue;
            }
            done.push(&folder.rel);
            let same = |s: &State| matches!(s, State::Folded(f) if f.rel == folder.rel);
            let files = count(rows.iter().filter(|(_, s)| same(s)).count(), "file");
            let path = self.ui.show(&folder.target);
            let path = format!("{path} (old folder link, {files})");
            self.ui.row(self.width, package, "detached", &path);
        }
    }

    /// Make the first column as wide as these names need.
    fn fit<'n>(&mut self, names: impl Iterator<Item = &'n str>) {
        let width = names.map(|n| plain(n).chars().count()).max();
        self.width = width.unwrap_or(0).max(3);
    }

    /// Show the state as it is after the work.
    fn finish(&mut self, done: bool, package: &str, link: &Link) {
        if !done {
            self.note(Outcome::Failed);
        }
        let state = self.repo.state(self.ui, link);
        self.row(package, link, &state);
    }

    /// Without files, or all of them are in .moyignore.
    fn all_left(&self, package: &Package) -> bool {
        let mut links = package.links.iter();
        links.all(|l| is_left(l, &self.repo.state(self.ui, l)))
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

    /// A package that cannot be attached as it is.
    fn warn_bad(&mut self, package: &Package) -> bool {
        let Some(why) = &package.bad else {
            return false;
        };
        let name = plain(&package.name);
        self.ui.say(&format!("cannot attach {name}\n{why}"));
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
                self.ui.say(&format!("{}\n{why}", text::NO_UNDO));
                if let Some((now, was)) = &undo.moved {
                    let (now, was) = (self.ui.show(now), self.ui.show(was));
                    self.ui.say(&format!("your {was} is safe as {now}"));
                }
                if let Some((old, file)) = &undo.replaced {
                    let (old, file) = (self.ui.show(old), self.ui.show(file));
                    self.ui.say(&format!("the old {file} is safe as {old}"));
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
                return Err(text::CHANGED.into());
            }
            kept = disk::replace_same(&self.repo.root, &link.source, &link.target, undo)?;
            Ok(())
        });
        self.finish(done, package, link);
        self.say_kept(kept.as_deref());
    }

    /// Attach a file, unless it is in .moyignore. A dead link is removed anyway.
    fn attach_listed(&mut self, package: &str, link: &Link) {
        let linked = matches!(
            self.repo.state(self.ui, link),
            State::Attached { .. } | State::Orphaned(_) | State::Moved(_)
        );
        if !link.ignored || linked {
            self.attach_link(package, link);
        }
    }

    fn attach_link(&mut self, package: &str, link: &Link) {
        let ui = self.ui;
        let state = self.repo.state(ui, link);
        let what = format!("attach {}", ui.show(&link.target));
        match &state {
            // Not wanted: its dead link may go, and nothing else happens. Another
            // package may have opened the folder in the meantime.
            _ if link.ignored && !is_linked(&state) => {}
            State::Folded(_) if link.ignored => {}
            State::Attached { .. } | State::Blocked(_) => self.row(package, link, &state),
            State::Folded(folder) => {
                if ui.dry {
                    return self.plan("attach", package, link);
                }
                let what = format!("open the folder link {}", ui.show(&folder.target));
                let done = self.attempt(&what, |_| self.unfold(package, folder));
                self.finish(done, package, link);
            }
            // The file is gone, or not wanted: only remove the dead link.
            State::Orphaned(_) if link.ignored || !disk::exists(&link.source) => {
                if ui.dry {
                    return self.plan("detach", package, link);
                }
                let what = format!("detach {}", ui.show(&link.target));
                let done = self.attempt(&what, |_| disk::remove_link(&link.target));
                self.finish(done, package, link);
                self.remove_empty(link);
            }
            State::Orphaned(old) | State::Moved(old) => {
                if ui.dry {
                    return self.plan("attach", package, link);
                }
                let done = self.attempt(&what, |undo| {
                    disk::remove_link(&link.target)?;
                    undo.unlinked = Some((old.clone(), link.target.clone()));
                    disk::make_link(&link.source, &link.target)
                });
                self.finish(done, package, link);
            }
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
                    kept = disk::replace_same(&self.repo.root, &link.source, &link.target, undo)?;
                    Ok(())
                });
                self.finish(done, package, link);
                self.say_kept(kept.as_deref());
            }
            _ => self.solve_conflict(package, link, &state),
        }
    }

    /// Turn the link of a whole folder into a folder with a link for each file.
    fn unfold(&self, package: &str, folder: &Link) -> Result<(), String> {
        let all = self.repo.package(self.ui, package)?.links;
        // After the dotfiles folder has moved, all that was attached stays so.
        let moved = self.repo.moved(&folder.target, &folder.source).is_some();
        let is_rules = |l: &Link| l.rel.file_name().is_some_and(rule::is_rules);
        let links: Vec<(PathBuf, PathBuf)> = all
            .into_iter()
            .filter(|l| !l.ignored || (moved && !is_rules(l)))
            .filter_map(|l| Some((l.rel.strip_prefix(&folder.rel).ok()?.into(), l.source)))
            .collect();
        disk::unfold(&folder.target, &links)
    }

    /// Something else is in the way.
    fn solve_conflict(&mut self, package: &str, link: &Link, state: &State) {
        let ui = self.ui;
        let path = ui.show(&link.target);
        // Two files: which one is wanted?
        let files = matches!(state, State::File) && link.source.is_file() && link.target.is_file();
        let words: &[_] = match files {
            true => &["diff", "take", "back", "skip"],
            false => &["back", "skip"],
        };

        if ui.dry {
            match state {
                State::Foreign(to) => {
                    let path = format!("{path} -> {}", ui.show(to));
                    ui.row(self.width, package, "choose", &path);
                }
                _ => self.plan("choose", package, link),
            }
            self.detail(&words.join(" / "));
            return self.note(Outcome::Left);
        }

        ui.say("");
        match state {
            State::Foreign(to) => ui.say(&format!("{path} is a link to {}", ui.show(to))),
            _ => ui.say(&format!("{path} already exists")),
        }
        let answer = loop {
            match ui.ask(words, "skip") {
                "diff" => {
                    self.show_diff([('-', "dots", &link.source), ('+', "home", &link.target)])
                }
                answer => break answer,
            }
        };
        if answer == "skip" {
            return self.finish(true, package, link);
        }
        if answer == "take" {
            return self.renew(package, link);
        }
        let aside = disk::next_backup(&link.target);
        let done = self.attempt(&format!("attach {path}"), |undo| {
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

    /// The file in the system is the one that is wanted.
    fn renew(&mut self, package: &str, link: &Link) {
        let mut old = None;
        let mut kept = None;
        let what = format!("take {}", self.ui.show(&link.target));
        let done = self.attempt(&what, |undo| {
            old = Some(disk::renew(&link.source, &link.target, undo)?);
            kept = disk::replace_same(&self.repo.root, &link.source, &link.target, undo)?;
            Ok(())
        });
        self.finish(done, package, link);
        if done {
            self.say_kept(old.as_deref());
            self.say_kept(kept.as_deref());
        }
    }

    /// `-` is the file in the package, `+` the other one.
    fn show_diff(&self, names: [(char, &str, &Path); 2]) {
        let ui = self.ui;
        let texts = names.map(|(.., path)| fs::read(path));
        let [Ok(ours), Ok(new)] = &texts else {
            for ((.., path), text) in names.iter().zip(&texts) {
                if let Err(e) = text {
                    ui.say(&format!("cannot read {}: {}", ui.show(path), reason(e)));
                }
            }
            return;
        };
        if ours == new {
            return ui.say(match disk::same(names[0].2, names[1].2) {
                Ok(true) => text::EQUAL,
                _ => text::RIGHTS,
            });
        }
        let texts = [ours, new].map(|text| std::str::from_utf8(text).ok());
        let [Some(old), Some(now)] = texts.map(|text| text.filter(|t| !t.contains('\0'))) else {
            for ((sign, name, path), text) in names.iter().zip([ours, new]) {
                let size = count(text.len(), "byte");
                let line = format!("{}   {size}", ui.show(path));
                ui.change(*sign, &format!("{name}   "), [&line, "", ""]);
            }
            return ui.say(&format!("\n{}\n", text::NO_TEXT));
        };
        for (sign, name, path) in names {
            ui.change(sign, &format!("{name}   "), [&ui.show(path), "", ""]);
        }
        ui.say("");
        let Some((lines, all)) = diff::lines(old, now) else {
            return ui.say(&format!("{}\n", text::TOO_LONG));
        };
        let last = lines.iter().map(|line| line.number).max();
        let width = last.unwrap_or(0).to_string().len().max(2);
        let space = " ".repeat(width + 7);
        for line in &lines {
            if line.gap {
                ui.say(&format!("{space}..."));
            }
            let [a, b, c] = &line.parts;
            ui.change(
                line.sign,
                &format!("{:width$}     ", line.number),
                [a, b, c],
            );
        }
        if all > lines.len() {
            let more = count(all - lines.len(), "more changed line");
            ui.say(&format!("\n{space}{more}"));
        }
        ui.say("");
    }

    /// here, skip, stay
    fn describe(&self, news: &disk::News) -> Vec<String> {
        let mut lines = Vec::new();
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
        let name = |path: &Path| plain(&path.to_string_lossy());
        let names = |paths: &[PathBuf]| paths.iter().map(|p| name(p)).collect();
        list("here", names(&news.extra));
        let skips = news.skips.iter();
        list(
            "skip",
            skips
                .map(|(p, n)| format!("{} ({})", name(p), count(*n, "file")))
                .collect(),
        );
        let stays = news.stays.iter();
        list(
            "stay",
            stays
                .map(|(p, why)| format!("{} ({why})", name(p)))
                .collect(),
        );
        lines
    }

    fn detach_link(&mut self, package: &str, link: &Link) {
        let ours = matches!(
            self.repo.state(self.ui, link),
            State::Attached { own: true } | State::Orphaned(_) | State::Moved(_)
        );
        self.detach_file(package, link);
        if ours && !self.ui.dry {
            self.remove_empty(link);
        }
    }

    /// The folders around a link that was removed may be empty now.
    fn remove_empty(&self, link: &Link) {
        for rel in link.rel.ancestors().skip(1) {
            if rel.as_os_str().is_empty()
                || repo::is_shared(rel)
                || fs::remove_dir(self.ui.home.join(rel)).is_err()
            {
                break;
            }
        }
    }

    fn detach_file(&mut self, package: &str, link: &Link) {
        let ui = self.ui;
        let state = self.repo.state(ui, link);
        let path = ui.show(&link.target);
        let was_attached = match &state {
            State::Attached { own: true } | State::Orphaned(_) | State::Moved(_) => {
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
                return ui.say(text::NOT_OURS);
            }
        };

        let Some(backup) = disk::newest_backup(&link.target) else {
            if !ui.dry {
                self.finish(true, package, link);
            }
            return;
        };
        let shown = ui.show(&backup);
        // It may be the config from before moy, or an old version of the
        // package after `take`. Nothing tells which, so it can be looked at.
        let words: &[_] = match link.source.is_file() && disk::is_file(&backup) {
            true => &["diff", "undo", "skip"],
            false => &["undo", "skip"],
        };
        if ui.dry {
            ui.row(self.width, package, "choose", &shown);
            return self.detail(&words.join(" / "));
        }
        ui.say(&format!("\n{shown} exists"));
        loop {
            match ui.ask(words, "skip") {
                "diff" => self.show_diff([('-', "dots", &link.source), ('+', "back", &backup)]),
                "skip" => return self.finish(true, package, link),
                _ => break,
            }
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
