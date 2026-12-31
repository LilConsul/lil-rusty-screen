//! Asks GitHub.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{Known, Release, web};

/// It leaves out drafts and prereleases.
pub const ADDRESS: &str = "https://api.github.com/repos/LilConsul/lil-rusty-screen/releases/latest";
const LARGEST: usize = 1 << 20;

/// Asks `address` for the newest release and remembers it in `file`. A failure changes nothing, so
/// that the next look asks again.
pub fn check(file: &Path, address: &str, now: SystemTime) -> Result<Known, String> {
    let answer = web::get(address, LARGEST).map_err(|problem| problem.text)?;
    let release = Release::read(&answer)?;
    let now = now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let change = |known: &mut Known| {
        known.answered = Some(now);
        known.release = Some(release);
    };
    Known::change(file, change).map_err(|error| format!("{}: {error}", file.display()))?;
    Ok(Known::load(file))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::Version;
    use crate::tests::{Folder, serve};

    #[test]
    fn a_failed_check_keeps_what_was_known() {
        let folder = Folder::new("check");
        let file = folder.0.join("updates.json");
        let now = UNIX_EPOCH + Duration::from_secs(1000);
        let latest = include_str!("../tests/latest.json");
        let known = check(&file, &serve("200 OK", latest), now).unwrap();
        assert_eq!(known.answered, Some(1000));
        assert_eq!(known.release.as_ref().unwrap().version, Version([0, 1, 0]));
        assert_eq!(Known::load(&file), known);

        for address in [
            serve("403 Forbidden", "no"),
            serve("200 OK", "<html>Welcome to our hotel"),
        ] {
            assert!(check(&file, &address, now + Duration::from_secs(9)).is_err());
            assert_eq!(Known::load(&file), known);
        }
    }
}
