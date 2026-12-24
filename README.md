# moy

A small dotfiles manager. Your configs live in one folder, `moy` links them into place.

```
$ moy
stable: moy @ 0.1.0
folder: ~/.dotfiles

moy a [name] attach
moy d [name] detach
moy s [name] status
moy c [path] config

moy a / d --dry-run
```

I made it for myself and use it on a Mac with an Intel processor, so that is the only ready binary for now. Want it on another Mac or on Linux? Build it yourself, see [Build](#build). Builds for more systems may come later.

## Commands

```
moy a [name] [path] attach
moy d [name]        detach
moy s [name]        status
moy c [path]        config
```

| Command | Does |
|---|---|
| `moy a` | show the status, ask, then attach all packages |
| `moy a zsh` | attach one package |
| `moy a zsh ~/.zshrc` | move a config from the system into a package, and attach it |
| `moy d` | show the status, ask, then detach everything, moy too |
| `moy d zsh` | detach one package |
| `moy s` | show all packages |
| `moy s zsh` | show what matches a name |
| `moy c` | use the current folder, or show the configured one |
| `moy c ~/conf` | use another folder |

Add `--dry-run` to see what would happen. It asks nothing and changes nothing.

## The folder

Every folder inside `~/.dotfiles` is a package, and the paths in a package repeat your home folder:

```
~/.dotfiles/zsh/.zshrc                       ~/.zshrc
~/.dotfiles/nvim/.config/nvim                ~/.config/nvim
~/.dotfiles/starship/.config/starship.toml   ~/.config/starship.toml
```

Files get a link each. A folder gets one link as a whole. Folders shared by many programs, like `~/.config`, `~/.local` and `~/.ssh`, are never linked themselves, only what is inside.

## A new computer

1. Install `moy`.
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

## When something is already there

```
~/.abc already exists
same   1 file
diff   config.toml
here   themes/dark.toml
[b] back   [t] take   [s] skip
```

| Word | Meaning |
|---|---|
| `same` | the same in both places |
| `diff` | different content |
| `here` | only here on this computer, `take` can take it |
| `stay` | never taken: links, private keys, a nested `.git` |

| Answer | Meaning |
|---|---|
| `okay` | yes |
| `skip` | leave it alone |
| `back` | rename the old one to `.back`, then attach |
| `take` | copy the `here` files into the package, then `back` |
| `undo` | bring back a `.back`, or put things back after a failure |
| `redo` | try again after a failure |

The first letter is enough. Enter is always the safe answer. Without a terminal to ask in, `moy` takes the safe answer too. Set `MOY_STDIN=1` to feed the answers from a script.

## Settings

`moy` keeps its own config as a package too, at `~/.config/moy/moy.toml`. It lists packages you do not need on a system:

```toml
[skip]
macos = ["i3"]
linux = ["aerospace"]
```

## Good to know

- Your files are not lost: what is in the way becomes `.back`. Only something identical to the file or folder in the package is replaced without a question.
- After `moy d` your configs stay in the dotfiles folder. A config without a `.back` is then only there, and its program has no config until you attach it again.
- Private keys in `~/.ssh` and everything in `~/.gnupg` are never taken. Other secrets are up to you: read the `here` list before `take`.
- A program that writes into its own config folder now writes into `~/.dotfiles`. Use `.gitignore` for what you do not want to commit.
- The dotfiles folder holds only files. A package with a link inside is reported and not attached.
- Detach a package before you delete files from it. Otherwise a dead link stays behind, and `moy` no longer knows about it.
- Exit codes: `0` fine, `1` error, `2` something was left alone.

## Build

You need [Rust](https://rustup.rs), nothing else.

```
cargo build --release
```

The program is `target/release/moy`. Put it in a folder on your `PATH`.

## License

[MIT](LICENSE)
