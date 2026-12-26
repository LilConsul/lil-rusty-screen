//! The packages on crates.io. A published version cannot be deleted.

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use std::{env, thread};

use serde_json::Value;

use crate::Result;
use crate::process::{command, read};

/// crates.io takes five new packages at once, and then one in ten minutes.
const PAUSE: Duration = Duration::from_secs(610);
const TRIES: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sent {
    All,
    /// crates.io wants no more new packages for now.
    Limited,
}

pub fn publish(root: &Path) -> Result {
    if env::var_os("CARGO_REGISTRY_TOKEN").is_none_or(|token| token.is_empty()) {
        return Err("the environment crates-io has no secret CARGO_REGISTRY_TOKEN".into());
    }
    let metadata = ["metadata", "--no-deps", "--format-version", "1"];
    let packages = packages(&read(&mut command(root, "cargo", &metadata))?)?;
    let missing = || missing(root, &packages);
    send_all(missing, |names| send(root, names), || thread::sleep(PAUSE))
}

/// Sends what is missing until nothing is, so that a failed job can be started again.
fn send_all(
    missing: impl Fn() -> Result<Vec<String>>,
    mut send: impl FnMut(&[String]) -> Result<Sent>,
    mut pause: impl FnMut(),
) -> Result {
    for _ in 0..TRIES {
        let names = missing()?;
        if names.is_empty() {
            println!("crates.io has every package.");
            return Ok(());
        }
        println!("To publish: {}", names.join(", "));
        if send(&names)? == Sent::All {
            println!("Published.");
            return Ok(());
        }
        println!("Too many new packages for now. The next try is in ten minutes.");
        pause();
    }
    Err("crates.io still takes no new packages".into())
}

/// The names and versions of the packages that may be published.
fn packages(metadata: &str) -> Result<Vec<(String, String)>> {
    let metadata: Value = serde_json::from_str(metadata)?;
    let packages = metadata["packages"].as_array().ok_or("no packages")?;
    let text = |value: &Value| {
        value
            .as_str()
            .map(str::to_owned)
            .ok_or("no name or version")
    };
    packages
        .iter()
        // `publish = false` is an empty list of registries.
        .filter(|package| package["publish"].is_null())
        .map(|package| Ok((text(&package["name"])?, text(&package["version"])?)))
        .collect()
}

fn missing(root: &Path, packages: &[(String, String)]) -> Result<Vec<String>> {
    let mut missing = Vec::new();
    for (name, version) in packages {
        let url = format!("https://crates.io/api/v1/crates/{name}/{version}");
        let agent = "lil-rusty-screen release";
        let args = [
            "--silent",
            "--show-error",
            "--user-agent",
            agent,
            "--write-out",
            "\n%{http_code}",
        ];
        let answer = read(command(root, "curl", &args).arg(url))?;
        match answer.lines().last() {
            Some("200") => {}
            Some("404") => missing.push(name.clone()),
            status => return Err(format!("crates.io answered {status:?} about {name}").into()),
        }
    }
    Ok(missing)
}

fn send(root: &Path, names: &[String]) -> Result<Sent> {
    // release.yml has already built the packages, in a job without the token.
    let mut cargo = command(root, "cargo", &["publish", "--locked", "--no-verify"]);
    cargo.args(names.iter().flat_map(|name| ["--package", name]));
    let mut cargo = cargo.stderr(Stdio::piped()).spawn()?;
    let mut log = String::new();
    for line in BufReader::new(cargo.stderr.take().expect("it is piped")).lines() {
        let line = line?;
        eprintln!("{line}");
        log += &line;
        log.push('\n');
    }
    if cargo.wait()?.success() {
        Ok(Sent::All)
    } else if is_limit(&log) {
        Ok(Sent::Limited)
    } else {
        Err("cargo publish failed".into())
    }
}

fn is_limit(log: &str) -> bool {
    log.contains("429") || log.to_lowercase().contains("too many")
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    /// crates.io with its limit: five new packages, and one more after each pause.
    #[test]
    fn waits_when_crates_io_wants_no_more() {
        let there = RefCell::new(Vec::new());
        let (free, pauses) = (Cell::new(5), Cell::new(0));
        let all: Vec<_> = (0..7).map(|number| format!("package{number}")).collect();
        let missing = || {
            let there = there.borrow();
            Ok(all
                .iter()
                .filter(|name| !there.contains(*name))
                .cloned()
                .collect())
        };
        let send = |names: &[String]| {
            for name in names {
                if free.get() == 0 {
                    return Ok(Sent::Limited);
                }
                free.set(free.get() - 1);
                there.borrow_mut().push(name.clone());
            }
            Ok(Sent::All)
        };
        let pause = || {
            pauses.set(pauses.get() + 1);
            free.set(free.get() + 1);
        };
        send_all(missing, send, pause).unwrap();
        assert_eq!(*there.borrow(), all);
        assert_eq!(pauses.get(), 2);
    }

    #[test]
    fn sends_nothing_twice() {
        send_all(|| Ok(Vec::new()), |_| panic!("nothing is missing"), || {}).unwrap();
    }

    #[test]
    fn other_errors_are_not_repeated() {
        let tries = Cell::new(0);
        let send = |_: &[String]| {
            tries.set(tries.get() + 1);
            Err("no network".into())
        };
        assert!(send_all(|| Ok(vec!["a".into()]), send, || {}).is_err());
        assert_eq!(tries.get(), 1);
    }

    #[test]
    fn gives_up_at_last() {
        let pauses = Cell::new(0);
        let pause = || pauses.set(pauses.get() + 1);
        assert!(send_all(|| Ok(vec!["a".into()]), |_| Ok(Sent::Limited), pause).is_err());
        assert_eq!(pauses.get(), TRIES);
    }

    #[test]
    fn private_packages_are_left_out() {
        let metadata = r#"{"packages": [
            {"name": "a", "version": "0.1.0", "publish": null},
            {"name": "xtask", "version": "0.1.0", "publish": []}
        ]}"#;
        assert_eq!(packages(metadata).unwrap(), [("a".into(), "0.1.0".into())]);
    }

    #[test]
    fn the_limit_is_recognized() {
        assert!(is_limit(
            "error: the remote server responded with an error (status 429 Too Many Requests)"
        ));
        assert!(is_limit(
            "You have published too many new crates in a short period of time"
        ));
        assert!(!is_limit(
            "error: the remote server responded with an error (status 403 Forbidden)"
        ));
    }
}
