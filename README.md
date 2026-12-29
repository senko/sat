# sat

[![CI](https://github.com/senko/sat/actions/workflows/ci.yml/badge.svg)](https://github.com/senko/sat/actions/workflows/ci.yml)

sat is a terminal for GNOME. A sidebar lists your shells, grouped in
projects. When something happens in a shell that you do not look at (a
command finishes or fails, a program such as Claude Code waits for you),
its row in the sidebar gets a coloured dot.

sat uses [libghostty-vt](https://ghostty.org) for terminal emulation and
GTK 4 with libadwaita for the user interface.

![sat with four projects in the sidebar. Claude Code in "SWB" waits for
input (orange dot), a command in "Cijene API" has finished (green dot), and
the visible shell shows the demo of the Rich Python
library.](docs/screenshot.png)

**Status:** early development. sat is made for one person's daily use. It
works for that, but expect missing features. [docs/roadmap.md](docs/roadmap.md)
shows what is done and what is planned.

## Features

- **Projects.** Each project has a name, a start directory and its shells.
  Reorder projects, and shells within a project, with drag and drop. sat
  saves the projects; after a restart they come back without shells.
- **Activity dots.** The row of a hidden shell shows a dot: blue (working),
  orange (needs you), green (done), red (failed).
- **Links.** URLs in the output and OSC 8 hyperlinks open with Ctrl+click,
  in GNOME's default application or a program that you configure. The
  right-click menu of a link can also copy it.
- **Mouse in full-screen programs.** vim, htop, tmux, Midnight Commander
  and similar programs get clicks, drags and the wheel. Hold Shift to
  select text instead.
- **Config file** in Ghostty's syntax: font, colours, cursor, scrollback,
  link command.
- **Minimal window.** The sidebar and one terminal. No tab bar, no splits,
  no settings window.

## Requirements

- Linux on x86_64. (The build downloads x86_64 builds of Zig and
  libghostty-vt.)
- GNOME on Wayland is the target. sat works on X11 (the automated tests
  use it), but X11 is not a target.
- GTK 4.18 and libadwaita 1.7, or later. Debian 13 (trixie) has these, and
  it is the only system on which sat is tested.
- To build: a C compiler and linker, pkg-config, Rust (through
  [rustup](https://rustup.rs)), [just](https://github.com/casey/just),
  curl and xz. `just install` also needs `desktop-file-validate`
  (desktop-file-utils).
- Network access for the first build only: `just deps` downloads Zig
  0.17.1 and the libghostty-vt 1.0.2 sources (checks their SHA-256 sums
  and keeps them in `~/.cache/sat`) and the Rust crates.

## Quick start

On Debian 13, install the build dependencies:

```sh
sudo apt install build-essential pkg-config libgtk-4-dev libadwaita-1-dev \
    just curl xz-utils git desktop-file-utils
```

Install Rust with [rustup](https://rustup.rs) if you do not have it. Then:

```sh
git clone https://github.com/senko/sat.git
cd sat
rustup toolchain install   # the Rust version that rust-toolchain.toml pins
just install
```

`just install` builds sat and installs it as `~/.local/bin/sat`, with a
desktop file in `~/.local/share/applications`. Start sat from the GNOME
overview, or run `sat` in a terminal.

- Try sat without installing it: `just run`.
- Update: `git pull`, then `just install`.
- Remove: `just uninstall`.

## Using sat

At the first start the sidebar has one empty project, "New Project".

- **New project:** the "New Project" button. The project's edit dialog
  opens: set the name and the start directory (`~` means your home
  directory). The first shell opens when the dialog closes.
- **Command:** a project can run a command instead of your shell in its
  new tabs, for example `ssh myserver`. Set it in the edit dialog; leave
  it empty for your shell. The command runs in your shell, so aliases,
  pipes and `&&` work. Ctrl+Z ends a program in a pipeline, and one that
  is not the last of several commands: there is no prompt to resume it.
- **New shell:** the "+" button of a project, or Ctrl+Shift+T. For a
  shell in another project, Ctrl+Shift+O opens the project palette: type
  the start of the project name, then Enter.
- **Edit or delete a project:** the edit button of the project. You can
  delete a project only when it has no open shells.
- **Reorder:** drag a project, or a shell within its project.
- **Sidebar width:** drag the edge between the sidebar and the terminal.

### Keys

| Keys | Action |
|------|--------|
| Ctrl+Shift+T | New shell in the current project |
| Ctrl+Shift+O | Project palette: new shell in the chosen project |
| Ctrl+Shift+W | Close the current shell (asks if a program runs in it) |
| Ctrl+PgUp, Ctrl+PgDn | Previous, next shell (across projects) |
| Ctrl+Shift+PgUp, Ctrl+Shift+PgDn | Move the current shell up, down |
| Ctrl+Shift+C, Ctrl+Shift+V | Copy, paste |
| Shift+PgUp, Shift+PgDn | Scroll back, forward by one page |
| Ctrl+= (or Ctrl++), Ctrl+-, Ctrl+0 | Larger, smaller, default font size (current terminal only) |
| Ctrl+Shift+Q | Close the window (asks if shells are open) |

All other keys go to the program in the terminal, including plain PgUp,
PgDn and Ctrl+Q.

### Mouse

- Drag to select text. Double click selects a word, triple click a line.
  Drag to the top or bottom edge of the terminal, or past it, to scroll
  while you select. The selection is also the primary selection: a middle
  click pastes it.
- Hold Ctrl to show the links. Ctrl+click opens a link; a right click on a
  link opens a menu with "Open Link" and "Copy Link".
- When a program uses the mouse (vim, htop and others), add Shift: Shift
  and drag selects text, Shift+Ctrl+click opens a link, Shift+right click
  opens the link menu.

## Configuration

sat reads `~/.config/sat/config` once, at start. There is no settings
window. A missing file means all defaults.

- [docs/config.md](docs/config.md): every key, its values and its default.
- [docs/config.example](docs/config.example): a file with every key
  commented out. Copy it to `~/.config/sat/config` and edit the lines that
  you want to change.
- A bad line never stops sat: sat ignores it and writes a warning to its
  standard error. Run `sat` in a terminal to see the warnings.
- Red dots for failed commands need one line in `~/.bashrc`. See
  [docs/config.md, "Failed commands in hidden shells"](docs/config.md#failed-commands-in-hidden-shells-bash).

Example:

```
font-family = DejaVu Sans Mono
font-size = 12
scrollback-lines = 50000
link-command = firefox --private-window %s
```

## Development

`just check` runs every check: format, clippy (warnings are errors),
cargo-deny, the desktop file check and all tests. The tests need more
packages than the build:

```sh
sudo apt install xvfb dbus-daemon desktop-file-utils vim \
    fonts-dejavu-mono fonts-noto-color-emoji fonts-droid-fallback
tools/install-cargo-deny.sh ~/.cargo/bin   # the pinned cargo-deny
```

The GUI tests start sat on their own virtual display (Xvfb) with their own
D-Bus session. They do not open windows on your desktop.
[docs/testing.md](docs/testing.md) describes the test layers.

CI (GitHub Actions) runs `just check` in a Debian 13 container for each
push to `main` and each pull request. A second workflow checks the
dependencies for security advisories every week
([ADR 0020](docs/adr/0020-continuous-integration.md)).

Other commands: `just --list`.

### How sat is made

Claude, Anthropic's AI coding agent, designs and writes the code, tests
and docs. The owner chooses the targets, confirms the acceptance criteria
and approves each commit. [CLAUDE.md](CLAUDE.md) has the workflow and
[docs/ground-rules.md](docs/ground-rules.md) the owner's requirements and
decisions.

## Documentation

| Document | Content |
|----------|---------|
| [docs/config.md](docs/config.md) | The config file |
| [docs/product.md](docs/product.md) | What sat must do |
| [docs/targets.md](docs/targets.md) | The use cases that must work, and their status |
| [docs/roadmap.md](docs/roadmap.md) | Milestones, acceptance criteria, backlog |
| [docs/architecture.md](docs/architecture.md) | Crates, data flow, external components |
| [docs/adr/](docs/adr/) | Design decisions (architecture decision records) |
| [docs/testing.md](docs/testing.md) | Tests and test tools |
| [docs/devlog.md](docs/devlog.md) | Development log, newest first |
| [docs/credits.md](docs/credits.md) | Projects and documents that gave ideas |

## License

MIT. See [LICENSE](LICENSE).

sat links libghostty-vt (MIT) statically and GTK, libadwaita and their
libraries (LGPL-2.1-or-later) dynamically.
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) lists all third-party
components and their licenses.
