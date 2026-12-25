# PRD: moy

| | |
|---|---|
| Status | v0.1.2 released on 2026-12-25, v0.2.0 in work |
| Date | 2026-12-24 |
| Owner | Oleh Bohatyi |
| License | MIT |
| Replaces | PRD `dots`, draft v0.1 |

## 1. Summary

`moy` is a small command-line tool that links config files from one folder into the home folder. It has four commands: attach, detach, status, config. It is the companion of the package manager `boy`: `boy i nvim` installs the program, `moy a nvim` attaches its config.

## 2. Problem

Existing dotfile managers either do too much (templates, encryption, git branches, profiles) or lack basic safety such as a dry run. Setting up a new computer should take a minute and never cost a file.

## 3. Principles

1. **Keep it simple.** Four commands, one option.
2. **Never lose a file.** Rename instead of delete, ask first, Enter is always the safe answer.
3. **Know little about git.** `moy` works with a folder. How the folder got there is not its business. It does not need git: `.moyignore` only has the same syntax as `.gitignore`, and `moy` reads it itself. `.gitignore` is not read.
4. **No bookkeeping.** The folder structure and the links are the whole state.
5. **Even words.** See section 5.

## 4. Not in scope

Git commands, templates, encryption, profiles, installing programs, Windows. Linux and Apple Silicon are not in scope for now.

## 5. Language

All output is in small letters, except names of the user's files. Paths in the home folder start with `~`, in error messages too. Control characters, line breaks, and characters that turn the direction of the text are written out in names, like `\u{1b}` and `\n`, so that a name cannot change the output.

| Where | Length | Words |
|---|---|---|
| Commands | 6 | `attach` `detach` `status` `config` |
| Dry run | 6 | `attach` `detach` `choose` |
| States | 8 | `attached` `detached` `orphaned` `conflict` |
| Answers | 4 | `okay` `skip` `diff` `take` `back` `undo` `redo` |
| Moving a folder in | 4 | `here` `skip` `stay` |

Every phrase that is always the same has 19 characters. They are together in `text.rs`, and a test counts them. A phrase with a name or a path is short, and what to do next is a line of its own:

```
~/.config is shared
choose a part of it
```

Every line of the help has 19 characters too, when the folder is `~/.dotfiles` and the version has five:

```
stable: moy @ 0.2.0
folder: ~/.dotfiles

moy a [name] attach
moy d [name] detach
moy s [name] status
moy c [path] config

moy a / d --dry-run
```

## 6. Commands

| Command | Does |
|---|---|
| `moy`, `moy --help` | help with version and folder, `folder: not set yet` before the first run |
| `moy a` | status, one question, then attach all packages |
| `moy a [name]` | attach one package, without the general question |
| `moy a [name] [path]` | move a config from the system into the package, and attach it. Only in the README, not in the help |
| `moy d` | status, one question, then detach everything including moy |
| `moy d [name]` | detach one package, without the general question |
| `moy d [name] [path]` | detach one file. Only in the README, not in the help |
| `moy s [name]` | status of all, or of what matches in package name or path, in any case |
| `moy c [path]` | configure the folder, or show it |

The full words work too. `--dry-run` works with `a`, `d` and `c`; `s` only reads anyway. There is no `--version`, the help shows it.

On the first run `moy`, `moy a` and `moy s` offer `~/.dotfiles` if it is there. `moy d` and `moy --help` do not ask.

Exit codes: `0` as asked, `1` error, `2` something was left alone (a conflict, or a question answered with `skip`).

## 7. The dotfiles folder

### 7.1 Layout

Every folder in the root is a package, except names that start with a dot. Files in the root are ignored. Take the path in the system and replace `~` by `~/.dotfiles/<package>`:

| In the system | In the folder |
|---|---|
| `~/.zshrc` | `~/.dotfiles/zsh/.zshrc` |
| `~/.config/nvim/init.lua` | `~/.dotfiles/nvim/.config/nvim/init.lua` |
| `~/.config/starship.toml` | `~/.dotfiles/starship/.config/starship.toml` |
| `~/.abc` | `~/.dotfiles/abc/.abc` |

### 7.2 What gets a link

- A file gets a link.
- Every folder is shared: `moy` goes inside and never links the folder itself. Missing folders are created. What a program writes there stays out of the dotfiles folder.
- There is no exception, not even for `moy` itself.
- Some folders belong to many programs. They are not moved in as a whole, and stay when they are empty: `.config`, `.config/systemd`, `.config/systemd/user`, `.local`, `.local/bin`, `.local/lib`, `.local/share`, `.local/share/applications`, `.local/state`, `.ssh`, `.gnupg`, `Library`, and in it `Application Support`, `Fonts`, `LaunchAgents`, `Preferences`.
- `.git`, `.DS_Store`, `.gitignore` and `.moyignore` in a package are never linked. A link of the last two that an earlier version made is shown until it is detached.
- Links are absolute.

`.moyignore` lists what `moy` leaves alone, in the syntax of `.gitignore`. It lies in a package and counts for its folder and everything below; the nearest one wins.

| A file in `.moyignore` | `moy` |
|---|---|
| only in the system | status does not call it new, a folder is moved in without it |
| in the package, not attached | no link, not in the status |
| in the package, attached | shown and kept until it is detached: a new rule never removes a link |
| named in `moy a [name] [path]` | refused |

- An ignored folder is not read.
- `moy.toml` itself cannot be ignored.
- `moy` reads the rules itself, so git does not have to be installed, and no setting of git matters. The answers are the ones of git: a test compares them for random rules.

### 7.3 First run

`moy` is configured when `~/.config/moy/moy.toml` leads to `<folder>/moy/.config/moy/moy.toml`. That link also tells where the folder is; the path is written nowhere.

Without it, `moy`, `moy a` and `moy s` are a first run:

| Situation | `moy a`, `moy s` | `moy` |
|---|---|---|
| `~/.dotfiles` exists | ask `config ~/.dotfiles?`; after `okay` the command goes on, after `skip` it points to `moy c`, exit code `2`. A `skip` for a file of `moy` counts too | asks the same; then the help, exit code `2` after `skip` |
| it does not exist | say so and point to `moy c` | the help, with `folder: not set yet` |
| dry run, or nobody to ask | point to `moy c` | the help, with `folder: not set yet` |

`moy d` never asks and points to `moy c`. `moy --help` never asks and shows the help.

No other folder name is looked for.

### 7.4 `moy c`

| Situation | `moy c` | `moy c [path]` |
|---|---|---|
| not configured | asks about the current folder | uses the path without a question |
| the path does not exist | | asks `create <path>?` |
| configured | shows the folder | the same folder: shows it; another: error, points to `moy d` |

Configuring creates the package `moy` with a commented `moy.toml` if it is missing, and attaches only this package. A `moy.toml` that is only in the system is moved into the package. The home folder, and any folder above it, is refused.

## 8. Behavior

### 8.1 Status

One line per link: package, state, path. `moy` itself is last.

```
nvim   attached   ~/.config/nvim/init.lua
zsh    detached   ~/.zshrc
tmux   conflict   ~/.tmux.conf -> ~/other/tmux.conf
moy    attached   ~/.config/moy/moy.toml
```

| State | Meaning |
|---|---|
| `attached` | the link is there |
| `detached` | nothing is there, an identical file, or a folder above is still linked as a whole: attach needs no question |
| `orphaned` | the link is there, but its file is gone from the dotfiles folder, or the whole folder has moved: attach needs no question |
| `conflict` | something else is there, and the user has to decide |

An arrow shows where a foreign link leads. Other reasons are in brackets.

Status compares contents to find what is identical.

To find orphaned links, `moy` looks into the home folder and into each folder there that a package has too, not deeper and nowhere else. A link counts if it leads to `<folder>/<package>/<the same path>`, as `moy` and GNU Stow make it, and nothing is there any more. Any other link is left alone, and so is a link to a file that just cannot be read.

After the dotfiles folder has moved, all links lead to `<old folder>/<package>/<the same path>`. Such a link is ours if the old folder is gone and this package still has the file. A folder on a disk in `/Volumes` that is not there now is not gone.

A folder that is still linked as a whole is one line:

```
nvim   detached   ~/.config/nvim (old folder link, 2 files)
```

Below the list, status tells about new files and folders:

```
found new in ~/.abc: new.toml, cache/
```

- Files first, then folders, at most three names: `a, b, c, 5 more`.
- It is only a notice: no question, the same exit code. `moy a` does not show it and never adds something new on its own.
- `moy` looks in the folders where the packages shown have a file directly, and not in the folders above them. Not in the home folder, and not in the folders of many programs in 7.2.
- Not counted: links, backups, what is in any package, what is in `.moyignore` of any package with this folder, and a folder that has nothing else in it.

### 8.2 Attach

`moy a` shows the status, then asks once. Nothing is asked if everything is attached.

```
attach all of them?
[o] okay   [s] skip
```

Then, or directly with a name:

| At the target | Action |
|---|---|
| nothing | create the link, and missing parent folders |
| the right link | nothing |
| an orphaned link | remove it, and folders that are empty then; if another package has the file now, link to that one |
| a link into the old place of a dotfiles folder that has moved | renew it, also if the file is in `.moyignore` or its package in `[skip]`: it was attached |
| identical file | replace by the link, without a question |
| a folder above is linked as a whole into the package, by 0.1.0 or GNU Stow | make it a normal folder with a link for each file, without a question |
| a folder above is a foreign link | show as conflict, change nothing |
| different file | ask `diff`, `take`, `back`, `skip` |
| a foreign link, or a folder where a file should be | ask `back`, `skip` |
| impossible (parent is not a folder, target contains the dotfiles folder, and so on) | show as conflict, change nothing |

`skip` affects one path, the rest goes on. Files that are only at the target are not looked at.

Identical means the same size, bytes and executable bits. Dates are ignored.

### 8.3 Move in: `moy a [name] [path]`

- Only in the system: copy into the package, compare, replace the original by a link.
- A folder: list what is new, ask `okay` or `skip`, then move file by file. The folder stays. Only files directly in it are taken; a folder inside is one line, `skip   cache/ (150 files)`, and is added by its own path. The question lists up to 20 names per word, a dry run lists all.
- Not taken from a folder, shown as `stay`: links, a nested `.git`, `.gitignore`, and what is in `.moyignore`.
- Only in the package: attach.
- Several paths, as the shell makes them of `~/.config/nvim/*.lua`: one after the other. One that fails does not stop the rest. The same holds for `moy d`.
- In both: the questions of 8.2.
- Refused: paths outside home, the folders of many programs in 7.2, links.
- Names are taken from the disk, not from the command: macOS finds `~/.zshrc` also as `~/.ZSHRC`. If the package has the file already, its name counts. The same holds for `moy d [name] [path]` and for the name of a package.

### 8.4 Detach

`moy d` shows what is attached and where conflicts are, then asks:

```
detach all and moy?
your files are safe
moy will start anew
[o] okay   [s] skip
```

- Only links that lead into the dotfiles folder are removed, orphaned ones too, also after the folder has moved. Anything else is left alone.
- `moy d [name] [path]` does the same for one file. The next `moy a` links it again, unless it is in `.moyignore`.
- Folders that are empty afterwards are removed, except those of many programs in 7.2.
- The files stay in the dotfiles folder. Unless `undo` brings back a backup, a program has no config until the next attach.
- If a backup exists, `moy` asks `diff`, `undo` or `skip`. `undo` brings back the newest one. After `take` that is the old version of the package. `moy` does not remember where a backup is from, but `diff` shows how it differs from the package: `dots` and `back`. This also works later, when the link is already gone.
- `moy` itself goes last. The next run is a first run.
- If a package cannot be read or has a link in it, `moy` does not know all of its links, and some may stay. `moy` stays too, and asks `detach all but moy?`. Run `moy d` again when the package is in order. A skipped package counts too, since it may still be attached. `moy d moy` detaches `moy` in any case.

### 8.5 Dry run

Same order as the real run, no questions, ends with `nothing changed yet`.

```
nvim   attach   ~/.config/nvim/init.lua
zsh    choose   ~/.zshrc
                diff / take / back / skip

nothing changed yet
```

### 8.6 Answers

| Answer | Meaning | Default |
|---|---|---|
| `okay` | yes | |
| `skip` | leave alone | everywhere except failures |
| `diff` | show the difference, then ask again | |
| `take` | the version in the system goes into the package, the old one of the package becomes `.back` in the system, then attach | |
| `back` | rename to `.back`, then attach | |
| `undo` | bring back what was there | failures |
| `redo` | try again | |

The first letter is enough. Enter, end of input, or no terminal give the default. `MOY_STDIN=1` reads answers from standard input.

### 8.7 Backups

`<name>.back`, then `.back.2`, `.back.3`. A backup is never overwritten. The highest number is the newest. Backups are always in the system, never in the dotfiles folder, also the old version of the package after `take`.

`take` copies the old version to the backup first, then puts the new one into the package in one step, and then sets the link. A failure on the way brings the old version back.

`diff` compares line by line. `moy` does this itself and runs no other program.

```
- dots   ~/.dotfiles/zsh/.zshrc
+ home   ~/.zshrc

-  2     HISTSIZE=1000
+  2     HISTSIZE=50000
         ...
+  9     alias v='nvim'
```

- Only changed lines, each with its number in its own file. `...` stands for lines that are the same.
- At most 10 lines, then `25 more changed lines`. Long lines are cut around the change.
- In a terminal the lines are red and green, and the changed part of a line stands out.

For files that are not text it only shows both sizes.

### 8.8 Failures

Before anything is renamed, `moy` creates and removes a test link in the same folder, so missing rights or a full disk show up first. Before an original is removed, its copy is written to the disk for real, so a power cut cannot lose it. Some disks, mostly in a network, cannot promise that; there `moy` does what the disk can. If a step fails, it gives the reason and asks `redo` or `undo`. If undo fails too, it says where the file is.

### 8.9 Never taken into the folder

- Links and special files.
- A nested `.git`, when a folder is moved in.

A link found inside the dotfiles folder is reported, and its package is not attached. The same goes for a folder that cannot be read; the other packages go on.

### 8.10 Settings

`~/.config/moy/moy.toml` has one optional table:

```toml
[skip]
macos = ["i3"]
linux = ["aerospace"]
```

Skipped packages are not attached and not shown, unless they are attached already. Detach still works. Anything unknown in the file is an error with a line number.

## 9. Technical

- Rust, edition 2024, no third-party crates. The version is pinned in `rust-toolchain.toml`, for CI and the release too, and updated by hand.
- `main.rs` arguments, `cmds.rs` the commands, `repo.rs` folder, packages and states, `disk.rs` changes on disk, `diff.rs` the difference between two texts, `cnfg.rs` `moy.toml`, `rule.rs` `.moyignore`, `term.rs` output and questions, `text.rs` the phrases that are always the same. File names have four letters.
- Unit tests next to the code. `tests/runs.rs` runs the real binary in a temporary home folder. One test there does random things, and every command of `moy` among them has to keep the content of every file somewhere.
- Only macOS on Intel is supported, built for 10.12 and later. CI, tests and the release use only this system, like `boy`.
- The Linux parts of the code stay, but are not tested or released for now.
- Releases are on GitHub only, not on crates.io. The archive is `moy-<version>-x86_64-apple-darwin.tar.gz` with the binary at its root, next to `SHA256SUMS`. This is the format of `boy`.
- Before a release is published, the built binary must start and support macOS 10.12.
- The license is MIT, like `boy`.
- The version is set only in `Cargo.toml`. A release fails if the tag does not match it.

## 10. Known limits

- If a whole folder or package is deleted while attached, and no other package has that folder, its orphaned links are not found. `moy d [name]` before deleting avoids that.
- Links into a disk in `/Volumes` stay a conflict after the disk was removed or renamed.
- A link to a file that was deleted before the dotfiles folder has moved is not found any more.
- A new file next to a config is not in the dotfiles folder until `moy a [name] [path]`.
- A program that saves by replacing a file replaces the link too. Status then shows a conflict. If it happens to `moy.toml`, `moy` starts anew; `take` puts the edited file into the package.
- When a folder link becomes a folder, everything in the package gets a link, also a cache that a program has written there.
- Backups of whole folders made by 0.1.0 are only offered while the folder link is still there.
- Two packages with the same target conflict with each other.
- There is no check for secrets. The user decides what goes into the dotfiles folder.

## 11. Success criteria

1. New computer: with `~/.dotfiles` in place, `moy a` attaches everything in one run.
2. A second `moy a` changes nothing.
3. After `back`, then `moy d` and `undo`, the original files are in place.
4. A dry run leaves the disk untouched.

## 12. Workflow

1. One issue in Linear, one git worktree, one branch, one pull request.
2. A pull request needs green CI: format, clippy and tests on macOS Intel.
3. Claude reviews every pull request on its own when it is opened. It only comments and never blocks a merge. A comment with `@claude` asks for another review or an answer.
4. The owner reads the review and decides. After green, the pull request is squash-merged into `main`.
5. The commit is one line in the Conventional Commits format, without a co-author.
6. Manual tasks have an issue, but no pull request. A bug found there gets its own issue and pull request.

## 13. Roadmap

One milestone per heading, one issue per row, in this order.

### M1 Core

| # | Task | Done when | How |
|---|---|---|---|
| 1 | Import the code | The code is on `main`, failure messages show `~`, CI is green on macOS Intel | pull request |

### M2 Repository

| # | Task | Done when | How |
|---|---|---|---|
| 2 | Add the MIT license | `LICENSE` exists and `Cargo.toml` names it | pull request |
| 3 | Add Claude review | A new pull request gets a review without asking | pull request, the owner adds the secret |
| 4 | Protect `main` | Changes come only by pull request with green CI | settings on GitHub |

### M3 Real use

| # | Task | Done when | How |
|---|---|---|---|
| 5 | Try the layout in 7.1 with made-up configs in temporary folders | `moy s` shows every package | manual |
| 6 | Use on the Intel Mac | Attach, conflict, take and detach tried by hand | manual |
| 7 | Make status and detach say what really happens | `moy s` and `moy a --dry-run` agree on identical files, the README says what `moy d` leaves behind | pull request |
| 8 | Set up a clean computer | Criterion 1 in section 11 holds | manual |

### M4 Release

| # | Task | Done when | How |
|---|---|---|---|
| 9 | Match the archive name with what `boy` expects | `boy` finds the archive of the release | pull request, if needed |
| 10 | Release `v0.1.0` | The release has the archive and `SHA256SUMS` | tag |
| 11 | Install through `boy` | `boy i moy` works on the Intel Mac | in `boy`, if needed |

### M5 Link files only (v0.1.1)

| # | Task | Done when | How |
|---|---|---|---|
| 12 | Link only files, every folder is shared | New files in `~/.ammonite` stay out of the dotfiles folder, folder links of 0.1.0 are converted, the old way works with `MOY_LIST=1` until row 21 | pull request |
| 13 | Make status and moving a folder in easier to read | Old folder links are one line, a folder is taken one level deep, `moy s` tells what is new, the first column fits | pull request |
| 14 | Remove the private key check | A key is a file like any other, `.ssh` and `.gnupg` stay shared folders | pull request |
| 15 | Add `.moyignore` and detach a single file | What a program keeps next to the configs is left alone, `moy d [name] [path]` works | pull request |

### M6 Fixes and Rust update (v0.1.2)

| # | Task | Done when | How |
|---|---|---|---|
| 16 | Update to Rust 1.101.0 and edition 2024 | The version is pinned, the binary still supports macOS 10.12 | pull request |
| 17 | Show and remove dead links | A link to a file that is gone from the dotfiles folder is shown, and can be removed | pull request |
| 18 | Take the name of a file from the disk | `moy a zsh ~/.ZSHRC` does not rename `~/.zshrc` | pull request |
| 19 | Escape control characters in the output | The name of a file cannot change the output | pull request |
| 20 | Protect secrets on GitHub | Secret scanning and push protection are on. Tags and releases stay open, so that a failed release can be repaired | settings on GitHub |

### M7 See and take changes (v0.2.0)

| # | Task | Done when | How |
|---|---|---|---|
| 21 | Remove the deprecated code | `MOY_LIST` is gone, old folder links are still opened | pull request, when the owner says so |
| 22 | Add the answers `diff` and `take` to a conflict | A newer config in the system can be compared and taken into the package | design first, then pull request |
| 23 | Write a copy to the disk before the original is removed | A power cut cannot lose a file | pull request |
| 24 | Test random actions | After any of them, every file still exists somewhere | pull request |
| 25 | Read `.moyignore` without git | `moy s` works on a computer without git, the answers are the ones of git | pull request |
| 26 | Repair the links after the dotfiles folder has moved | `mv`, `moy c [path]` and `moy a` are enough | pull request |
| 27 | Fix small faults in status, detach and help | One unreadable folder does not stop the rest, `moy` shows the help also when the first run is skipped | pull request |
| 28 | Take several files, name new files, compare a backup | `moy a nvim ~/.config/nvim/*.lua` works, `moy s` gives names, `moy d` offers `diff` | pull request |
| 29 | Give fixed phrases 19 characters | A test counts them | pull request |
| 30 | Set the version to 0.2.0 | `skip` on the first run ends with exit code `2` in every command | pull request |

### Later, if needed

| Idea | Note |
|---|---|
| Design the colors of the output | One meaning for each color, the same in `boy`. Until then they stay as they are |
| Switch to another folder with `moy c [path]` | Today: `moy d`, then `moy c [path]`. A folder that was moved needs no `moy d` |
| Binaries for Linux and Apple Silicon | Turn the CI and release jobs into a matrix |
| Publish on crates.io | GitHub Releases is enough for now |
| Support for files with secrets | Today: keep them out of the dotfiles folder. The README gives a tip for GitHub |
