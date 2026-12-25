# moy

A small dotfiles manager. Your configs live in one folder, `moy` links them into place.

```
$ moy
stable: moy @ 0.1.2
folder: ~/.dotfiles

moy a [name] attach
moy d [name] detach
moy s [name] status
moy c [path] config

moy a / d --dry-run
```

I made it for myself and use it on a Mac with an Intel processor, so that is the only ready binary for now. Want it on another Mac or on Linux? Build it yourself, see [Build](#build). Builds for more systems may come later.

## Install

With [boy](https://github.com/olehbohatyi/boy), my package manager:

```
boy i moy
```

Without it, download the archive from the [latest release](https://github.com/olehbohatyi/moy/releases/latest), unpack it, and put `moy` in a folder on your `PATH`. The program is not signed by Apple, so macOS blocks a copy that was downloaded with a browser. Allow it once:

```
xattr -d com.apple.quarantine moy
```

## Commands

```
moy a [name] [path] attach
moy d [name] [path] detach
moy s [name]        status
moy c [path]        config
```

| Command | Does |
|---|---|
| `moy a` | show the status, ask, then attach all packages |
| `moy a zsh` | attach one package |
| `moy a zsh ~/.zshrc` | move a file from the system into a package, and attach it |
| `moy a nvim ~/.config/nvim` | the same for the files directly in a folder |
| `moy a nvim ~/.config/nvim/*.lua` | the same for several files |
| `moy d` | show the status, ask, then detach everything, moy too, unless a package cannot be read or has a link in it |
| `moy d zsh` | detach one package |
| `moy d zsh ~/.zshrc` | detach one file |
| `moy s` | show all packages |
| `moy s zsh` | show what matches a name |
| `moy c` | use the current folder, or show the configured one |
| `moy c ~/conf` | use another folder |

Add `--dry-run` to see what would happen. It asks nothing and changes nothing.

## The folder

Every folder inside `~/.dotfiles` is a package, and the paths in a package repeat your home folder:

```
~/.dotfiles/zsh/.zshrc                       ~/.zshrc
~/.dotfiles/nvim/.config/nvim/init.lua       ~/.config/nvim/init.lua
~/.dotfiles/starship/.config/starship.toml   ~/.config/starship.toml
```

Every file in a package gets its own link. Folders are never linked: `moy` creates them in your home if they are missing, and links the files inside. So what a program writes next to its config, like a cache, stays out of `~/.dotfiles`.

A new file in `~/.config/nvim` is not in your dotfiles by itself. `moy s` tells you about it below the list:

```
found new in ~/.config/nvim: new.lua, themes/
```

Add it with `moy a nvim ~/.config/nvim/new.lua`. To hear nothing about a file, see [.moyignore](#moyignore).

## .moyignore

Some programs keep their own files next to your configs. List them in a file called `.moyignore`, in the package, next to the files it is about. The syntax is the one of `.gitignore`:

```
~/.dotfiles/amm/.ammonite/.moyignore

history
cache/
*.jar
```

It counts for its folder and everything below. `moy` leaves these files alone:

- `moy s` does not call them new, and `moy a amm ~/.ammonite` does not take them. An ignored folder is not even read, however big it is.
- A file that is in the package gets no link. So a file you have detached with `moy d amm ~/.ammonite/old.sc` stays detached if you list it. If it is still attached, a new rule changes nothing until you detach it.

`.moyignore` itself never gets a link. Commit it with the rest, it then counts on all your computers.

## A new computer

1. [Install](#install) `moy`.
2. Put your dotfiles folder at `~/.dotfiles`, for example with `git clone`.
3. Run `moy`. It finds the folder and asks `config ~/.dotfiles?`
4. Run `moy a`.

## Your first dotfiles

```
moy c ~/.dotfiles
moy a zsh ~/.zshrc
moy a nvim ~/.config/nvim
```

`moy` creates the folder, moves the configs into it and leaves links in their place.

For a folder it lists the files first and asks. It takes one level only: folders inside are counted, and you name them to add them.

```
~/.abc
here   new.toml
skip   cache/ (150 files)
take 1 file into ~/.dotfiles/abc/.abc?
[o] okay   [s] skip
```

These stay where they are: what is in `.moyignore`, links and a nested `.git`. If a program keeps its own files directly in the folder, add yours one by one, or list the others in `.moyignore`.

## Secrets

`moy` has no support for files with secrets yet, and it does not look for them. So keep keys and passwords out of your dotfiles, above all if they are public.

> [!TIP]
> If your dotfiles are on GitHub, let it watch out for you. Open `Settings`, `Advanced Security` in your repository and turn on `Secret Protection` and `Push protection`. GitHub then stops a push when it finds a key or token it knows. This is free for public repositories, and the repository of `moy` uses it too. [More about it](https://docs.github.com/en/code-security/secret-scanning/introduction/about-push-protection)

## Coming from 0.1.0

`moy` 0.1.0 and GNU Stow link whole folders. The next `moy a` turns such a link into a normal folder with a link for each file. Everything in the package gets a link then, so first delete from the package what a program has written into it, or list it in `.moyignore`.

## When something is already there

```
~/.zshrc already exists
[d] diff   [t] take   [b] back   [s] skip
```

| Answer | Meaning |
|---|---|
| `okay` | yes |
| `skip` | leave it alone |
| `diff` | show the first 10 changed lines, then ask again: `dots` is the file in the package, `home` the one in your home folder |
| `take` | the file in your home folder is the right one: put it into the package, and keep the old version of the package as `.back` |
| `back` | the file in the package is the right one: rename the other one to `.back`, then attach |
| `undo` | bring back a `.back`, or put things back after a failure. Before that, `diff` shows how the `.back` differs from the file in the package |
| `redo` | try again after a failure |

`diff` and `take` are only there for two files, not for a link to somewhere else.

Some programs save by writing a new file, and your link is gone then. `take` brings the newer config into the package and links it again.

The first letter is enough. Enter is always the safe answer. Without a terminal to ask in, `moy` takes the safe answer too. Set `MOY_STDIN=1` to feed the answers from a script.

## Settings

`moy` keeps its own config as a package too, at `~/.config/moy/moy.toml`. It lists packages you do not need on a system:

```toml
[skip]
macos = ["i3"]
linux = ["aerospace"]
```

## Good to know

- Your files are not lost: what is in the way becomes `.back`, always in your home folder. Only something identical to the file in the package is replaced without a question.
- After `moy d` your configs stay in the dotfiles folder. Unless `undo` brings back a `.back`, a program has no config until you attach it again.
- `moy` finds your dotfiles folder through the link `~/.config/moy/moy.toml`. Edit the file in `~/.dotfiles`: an editor that replaces files would replace the link.
- `.gitignore` is only for git. `moy` does not read it and never links it. For rules of your own that count everywhere, use `~/.config/git/ignore`: git reads it by default, and `moy` links it like any config.
- The dotfiles folder holds only files. A package with a link inside is reported and not attached.
- `moy d` also removes the folders it leaves empty.
- If you delete or rename a file in `~/.dotfiles`, `moy s` shows its old link as `orphaned`, and the next `moy a` or `moy d` removes it. Run `moy d nvim` before you delete the whole package `nvim`: `moy` only looks into folders that a package still has.
- Want the dotfiles folder in another place? Move it, tell `moy` with `moy c ~/dots`, and run `moy a`: it renews all links after one question.
- Exit codes: `0` fine, `1` error, `2` something was left alone.

## Build

You need [Rust](https://rustup.rs), nothing else.

```
cargo build --release
```

The program is `target/release/moy`. Put it in a folder on your `PATH`.

## License

[MIT](LICENSE)
