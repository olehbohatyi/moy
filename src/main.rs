//! moy: attach, detach, status and config for dotfiles.

#[cfg(not(unix))]
compile_error!("moy supports macOS and Linux only");

mod cmds;
mod cnfg;
mod diff;
mod disk;
mod repo;
mod rule;
mod term;

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

/// What happened to one link, or to a whole run. Ordered by severity.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Outcome {
    /// Everything is as asked.
    Good,
    /// Something was left alone: a conflict, or a question answered with skip.
    Left,
    /// Something went wrong.
    Failed,
}

fn main() -> ExitCode {
    match run(std::env::args_os().skip(1).collect()) {
        Ok(Outcome::Good) => ExitCode::SUCCESS,
        Ok(Outcome::Failed) => ExitCode::from(1),
        Ok(Outcome::Left) => ExitCode::from(2),
        Err(message) => {
            term::err(&message);
            ExitCode::from(1)
        }
    }
}

fn run(args: Vec<OsString>) -> Result<Outcome, String> {
    let mut dry = false;
    let mut help = false;
    let mut words: Vec<OsString> = Vec::new();
    for arg in args {
        match arg.to_str() {
            Some("--dry-run") => dry = true,
            Some("--help" | "-h") => help = true,
            Some(s) if s.starts_with('-') => {
                return Err(format!(
                    "unknown option {}, run moy for help",
                    term::plain(s)
                ));
            }
            _ => words.push(arg),
        }
    }
    let ui = term::Ui::new(dry)?;
    if help {
        return cmds::help(&ui, false);
    }

    let mut words = words.into_iter();
    let Some(command) = words.next() else {
        return cmds::help(&ui, true);
    };
    let (first, second) = (words.next(), words.next());
    let too_many = || Err("too many arguments, run moy for help".to_string());
    if words.next().is_some() {
        return too_many();
    }
    let command = command.to_string_lossy();

    if matches!(&*command, "c" | "config") {
        if second.is_some() {
            return too_many();
        }
        return cmds::config(&ui, first.map(PathBuf::from));
    }
    let name = match first {
        Some(word) => Some(
            word.into_string()
                .map_err(|_| "a package name must be valid utf-8".to_string())?
                .trim_end_matches('/')
                .to_string(),
        ),
        None => None,
    };
    match (&*command, name, second) {
        ("a" | "attach", Some(name), Some(path)) => cmds::take_in(&ui, &name, &PathBuf::from(path)),
        ("a" | "attach", Some(name), None) => cmds::attach_one(&ui, &name),
        ("a" | "attach", None, _) => cmds::attach_all(&ui),
        ("d" | "detach", Some(name), None) => cmds::detach_one(&ui, &name),
        ("d" | "detach", Some(name), Some(path)) => {
            cmds::detach_file(&ui, &name, &PathBuf::from(path))
        }
        ("d" | "detach", None, _) => cmds::detach_all(&ui),
        ("s" | "status", name, None) => cmds::status(&ui, name.as_deref()),
        ("s" | "status", _, _) => too_many(),
        _ => Err(format!(
            "unknown command {}, run moy for help",
            term::plain(&command)
        )),
    }
}
