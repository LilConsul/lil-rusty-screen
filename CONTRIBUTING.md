# Contributing

Development needs Windows and the newest stable Rust (`winget install Rustlang.Rustup`).

## Setup

```powershell
winget install Casey.Just
cargo install --locked prek
just setup
```

`just setup` installs the [prek](https://github.com/j178/prek) hooks, which run formatting and clippy
on every commit, and turns on the commit message template.
Run `just` to see all commands.

## Run it

```powershell
# Sensors in the console
just run
# A picture of a theme, no display needed
just run --theme themes/default --preview target/preview.png
# A theme on the display
just run --theme themes/default
# Cycle colors for 30 minutes to fade traces of an old picture
just run --refresh 30
# The theme editor, away from your own settings
just editor --data target/data --fake
```

The console tool uses the [settings](docs/settings.md) of the monitor, except for `theme`; its flags win over them.
`--keep-on` leaves the display on while Windows sleeps or is locked, and `--no-shift` keeps the picture still.

## Before opening a pull request

```powershell
just check
```

If the editor looks different, run `just screenshots` too and commit the pictures.

CI runs `just lint` on pull requests, and `just test` on `main`
and on pull requests into it. No display or particular GPU is needed: tests handle missing hardware,
and `cargo run -- --fake` shows simulated sensors.

## Conventions

- Code, comments and commit messages are in English. Comments explain why, not what.
- Every `unsafe` block has a `// SAFETY:` comment; clippy enforces it.
- Dependency versions are set once, in the root `Cargo.toml`.
- One pull request covers one topic.

### Commit messages

Commits follow [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/):

```text
<type>(<scope>): <imperative summary>

<why the change is needed, if the summary does not say it all>

<footer: Closes #123, BREAKING CHANGE: ...>
```

For example, `feat(sensors): read CPU load without sysinfo`. The summary is lowercase, has no final
period, and the first line stays within 72 characters.

| Type | Use for |
|---|---|
| `feat` | New behavior for the user |
| `fix` | A bug fix |
| `perf` | Less CPU, memory or time for the same behavior |
| `refactor` | Code changes that do not change behavior |
| `docs`, `test` | Only documentation or only tests |
| `build`, `ci` | Dependencies and Cargo settings; GitHub workflows |
| `chore` | Other maintenance |
| `revert` | Undoing an earlier commit |

The scope is optional: `sensors` (`lrs-sensors`), `lcd` (`lrs-lcd`), `theme` (`lrs-theme`),
`cli` (`lil-rusty-screen`) or
`deps`. Mark a breaking change with `!` before the colon, as in `feat(cli)!: rename --list`, and
explain it in a `BREAKING CHANGE:` footer.

Contributions are licensed under [GPL-3.0-or-later](LICENSE), like the rest of the project.
