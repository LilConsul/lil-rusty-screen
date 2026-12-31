//! Version numbers: the pull request with a new one, and the tag that releases it.

use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::{env, fs, process};

use crate::Result;
use crate::process::{command, read, run};

const CHANGELOG: &str = "CHANGELOG.md";
const ACTIONS: &str = "https://github.com/LilConsul/lil-rusty-screen/actions/workflows/release.yml";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Version {
    major: u32,
    minor: u32,
    patch: u32,
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl FromStr for Version {
    type Err = String;

    fn from_str(text: &str) -> std::result::Result<Self, String> {
        let numbers: Option<Vec<u32>> = text.split('.').map(|part| part.parse().ok()).collect();
        match numbers.as_deref() {
            Some(&[major, minor, patch]) => Ok(Self {
                major,
                minor,
                patch,
            }),
            _ => Err(format!("not a version: {text}")),
        }
    }
}

impl Version {
    /// The version of the workspace in the text of its `Cargo.toml`.
    fn of(manifest: &str) -> Result<Self> {
        let version = manifest
            .lines()
            .find_map(|line| line.strip_prefix("version = \"")?.strip_suffix('"'))
            .ok_or("Cargo.toml on main has no version")?;
        Ok(version.parse()?)
    }

    /// `wanted` is `major`, `minor`, `patch` or a number.
    fn next(self, wanted: &str) -> Result<Self> {
        let Self {
            major,
            minor,
            patch,
        } = self;
        let next = match wanted {
            "major" => Self {
                major: major + 1,
                minor: 0,
                patch: 0,
            },
            "minor" => Self {
                major,
                minor: minor + 1,
                patch: 0,
            },
            "patch" => Self {
                major,
                minor,
                patch: patch + 1,
            },
            number => number.parse().map_err(|error| {
                format!("{error}. Use major, minor, patch or a number such as 0.2.0")
            })?,
        };
        if next <= self {
            return Err(
                format!("main already has {self}. To release that one: just release").into(),
            );
        }
        Ok(next)
    }
}

/// `manifest` with another version, also where our own packages need each other in exactly this one.
fn updated(manifest: &str, old: Version, new: Version) -> String {
    manifest
        .replacen(
            &format!("\nversion = \"{old}\""),
            &format!("\nversion = \"{new}\""),
            1,
        )
        .replace(
            &format!("version = \"={old}\""),
            &format!("version = \"={new}\""),
        )
}

/// `changelog` with `notes` as the section of `version`, above the older ones.
fn with_notes(changelog: &str, version: Version, notes: &str) -> Result<String> {
    let changelog = changelog.replace("\r\n", "\n");
    let notes = notes.replace("\r\n", "\n");
    let notes = notes.trim();
    if notes.is_empty() {
        return Err("the notes are empty".into());
    }
    if let Some(line) = notes
        .lines()
        .find(|line| line.starts_with("# ") || line.starts_with("## "))
    {
        return Err(format!("the notes may only have headings from ### on: {line}").into());
    }
    let heading = format!("## {version}");
    if changelog.lines().any(|line| line == heading) {
        return Err(format!("{CHANGELOG} already has {version}").into());
    }
    let (above, below) = match changelog.find("\n## ") {
        Some(at) => (&changelog[..at], &changelog[at..]),
        None => (&*changelog, ""),
    };
    Ok(format!(
        "{}\n\n{heading}\n\n{notes}\n{below}",
        above.trim_end()
    ))
}

/// The version on `main` at GitHub.
fn on_main(root: &Path) -> Result<Version> {
    run(&mut command(
        root,
        "git",
        &["fetch", "--quiet", "--tags", "origin", "main"],
    ))?;
    Version::of(&read(&mut command(
        root,
        "git",
        &["show", "origin/main:Cargo.toml"],
    ))?)
}

/// A checkout of `main` in a folder of its own, so the files and the branch here stay as they are.
struct Checkout<'a> {
    root: &'a Path,
    folder: PathBuf,
}

impl<'a> Checkout<'a> {
    fn new(root: &'a Path) -> Result<Self> {
        let folder = env::temp_dir().join(format!("lil-rusty-screen-bump-{}", process::id()));
        let args = ["worktree", "add", "--quiet", "--detach"];
        run(command(root, "git", &args).arg(&folder).arg("origin/main"))?;
        Ok(Self { root, folder })
    }
}

impl Drop for Checkout<'_> {
    fn drop(&mut self) {
        let args = ["worktree", "remove", "--force"];
        if let Err(error) = run(command(self.root, "git", &args).arg(&self.folder)) {
            eprintln!("warning: {} stays: {error}", self.folder.display());
        }
    }
}

/// Opens a pull request with a new version. Merging it releases that version (`release.yml`).
/// `notes` is a file with the text for the changelog and the release.
pub fn bump(root: &Path, wanted: &str, notes: Option<&Path>, dry_run: bool) -> Result {
    let old = on_main(root)?;
    let new = old.next(wanted)?;
    if read(&mut command(
        root,
        "git",
        &["tag", "--list", &format!("v{old}")],
    ))?
    .is_empty()
    {
        eprintln!("warning: {old} was never released");
    }

    let checkout = Checkout::new(root)?;
    let folder = &checkout.folder;
    let manifest = folder.join("Cargo.toml");
    fs::write(
        &manifest,
        updated(&fs::read_to_string(&manifest)?, old, new),
    )?;
    match notes {
        Some(file) => {
            let notes =
                fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))?;
            let changelog = folder.join(CHANGELOG);
            let text = with_notes(&fs::read_to_string(&changelog)?, new, &notes)?;
            fs::write(&changelog, text)?;
        }
        None => eprintln!("warning: without --notes, the release only lists its pull requests"),
    }
    run(&mut command(
        folder,
        "cargo",
        &["update", "--workspace", "--quiet"],
    ))?;
    run(&mut command(
        folder,
        "git",
        &["--no-pager", "diff", "--stat"],
    ))?;
    if dry_run {
        return Ok(());
    }

    let title = format!("chore: release {new}");
    let branch = format!("release/{new}");
    let body = format!(
        "Version {old} becomes {new}.\n\nMerging this builds the installer and the portable zip and \
         publishes the release on GitHub and crates.io, with the text for this version in \
         `{CHANGELOG}`. To change the text, edit it on this branch first."
    );
    // Without the hooks: they would build everything again here, and CI checks the pull request.
    let commit = [
        "commit",
        "--quiet",
        "--no-verify",
        "-m",
        &title,
        "--",
        "Cargo.toml",
        "Cargo.lock",
        CHANGELOG,
    ];
    run(&mut command(folder, "git", &commit))?;
    let push = [
        "push",
        "--quiet",
        "origin",
        &format!("HEAD:refs/heads/{branch}"),
    ];
    run(&mut command(folder, "git", &push))?;
    let open = [
        "pr", "create", "--base", "main", "--head", &branch, "--title", &title, "--body", &body,
    ];
    run(&mut command(folder, "gh", &open))
}

/// Tags `main`, and `release.yml` does the rest. For the first release, and if the one after a merged
/// `bump` failed before it had a tag.
pub fn release(root: &Path) -> Result {
    let tag = format!("v{}", on_main(root)?);
    let name = format!("refs/tags/{tag}");
    if !read(&mut command(
        root,
        "git",
        &["ls-remote", "--tags", "origin", &name],
    ))?
    .is_empty()
    {
        return Err(
            format!("{tag} is already released. For a new version: just bump patch").into(),
        );
    }
    let push = ["push", "origin", &format!("origin/main^{{commit}}:{name}")];
    run(&mut command(root, "git", &push))?;
    println!("{tag} is being built: {ACTIONS}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> Version {
        text.parse().unwrap()
    }

    #[test]
    fn next_version() {
        let old = version("0.9.4");
        for (wanted, new) in [
            ("patch", "0.9.5"),
            ("minor", "0.10.0"),
            ("major", "1.0.0"),
            ("0.12.3", "0.12.3"),
        ] {
            assert_eq!(old.next(wanted).unwrap(), version(new), "{wanted}");
        }
    }

    #[test]
    fn wrong_versions_are_refused() {
        for wanted in [
            "0.9.4",
            "0.9.3",
            "0.1.10",
            "1.0",
            "1.0.0.0",
            "v1.0.0",
            "1.0.0-rc1",
            "",
        ] {
            assert!(version("0.9.4").next(wanted).is_err(), "{wanted}");
        }
    }

    #[test]
    fn only_our_versions_change() {
        let manifest = "[workspace.package]\r\nversion = \"0.1.0\"\r\n\r\n[workspace.dependencies]\r\n\
            lrs-lcd = { path = \"crates/lrs-lcd\", version = \"=0.1.0\" }\r\nother = \"0.1.0\"\r\n\
            exact = { version = \"=1.1.0\" }\r\n";
        let old = Version::of(manifest).unwrap();
        let new = updated(manifest, old, version("0.2.0"));
        let expected = manifest
            .replace("\nversion = \"0.1.0\"", "\nversion = \"0.2.0\"")
            .replace("\"=0.1.0\"", "\"=0.2.0\"");
        assert_eq!(new, expected);
        assert!(new.contains("other = \"0.1.0\""));
    }

    #[test]
    fn notes_go_above_the_last_release() {
        let old = "# Changelog\r\n\r\nAbout.\r\n\r\n## 0.1.0\r\n\r\nFirst.\r\n";
        let new = with_notes(old, version("0.2.0"), "\r\nSecond.\r\n\r\n### New\r\n").unwrap();
        let expected =
            "# Changelog\n\nAbout.\n\n## 0.2.0\n\nSecond.\n\n### New\n\n## 0.1.0\n\nFirst.\n";
        assert_eq!(new, expected);

        let first = with_notes("# Changelog\n", version("0.1.0"), "First.").unwrap();
        assert_eq!(first, "# Changelog\n\n## 0.1.0\n\nFirst.\n");
    }

    #[test]
    fn notes_that_would_break_the_changelog_are_refused() {
        let old = "# Changelog\n\n## 0.1.0\n\nFirst.\n";
        for notes in ["", " \n", "Text\n## 0.2.0\n", "# Title\nText"] {
            assert!(
                with_notes(old, version("0.2.0"), notes).is_err(),
                "{notes:?}"
            );
        }
        assert!(with_notes(old, version("0.1.0"), "Again.").is_err());
    }

    /// `release.yml` finds the notes by this form.
    #[test]
    fn the_changelog_has_the_expected_form() {
        let changelog = fs::read_to_string(crate::root().join(CHANGELOG)).unwrap();
        let headings = changelog
            .lines()
            .filter_map(|line| line.strip_prefix("## "));
        let versions: Vec<_> = headings.map(version).collect();
        assert!(versions[0] <= version(env!("CARGO_PKG_VERSION")));
        assert!(versions.is_sorted_by(|newer, older| newer > older));
    }

    /// `bump` finds the version by the form of the text.
    #[test]
    fn the_manifest_has_the_expected_form() {
        let manifest = fs::read_to_string(crate::root().join("Cargo.toml")).unwrap();
        let old = Version::of(&manifest).unwrap();
        assert_eq!(old.to_string(), env!("CARGO_PKG_VERSION"));
        let new = updated(&manifest, old, version("99.0.0"));
        assert_eq!(Version::of(&new).unwrap(), version("99.0.0"));
        for line in new.lines().filter(|line| line.contains("path = \"crates/")) {
            assert!(line.contains("version = \"=99.0.0\""), "{line}");
        }
    }
}
