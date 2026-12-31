//! What GitHub says about a release.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// For everything that does not work here.
pub const PAGE: &str = "https://github.com/LilConsul/lil-rusty-screen/releases/latest";
const OUR_PAGES: &str = "https://github.com/LilConsul/lil-rusty-screen/";
const LARGEST: usize = 64 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Version(pub [u32; 3]);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: Version,
    pub page: String,
    /// `None` if it cannot be checked after the download.
    pub installer: Option<Installer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installer {
    pub url: String,
    pub size: usize,
    pub sha256: String,
}

#[derive(Deserialize)]
struct Answer {
    tag_name: String,
    html_url: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: usize,
    digest: Option<String>,
    browser_download_url: String,
}

impl Asset {
    /// `None` for other files, and for an installer that cannot be checked.
    fn installer(self) -> Option<Installer> {
        let digest = self.digest?;
        let sha256 = digest.strip_prefix("sha256:")?.to_ascii_lowercase();
        let is_hash = sha256.len() == 64 && sha256.bytes().all(|byte| byte.is_ascii_hexdigit());
        let is_good = self.name.ends_with("-setup.exe")
            && is_hash
            && self.size <= LARGEST
            && is_safe(&self.browser_download_url);
        is_good.then_some(Installer {
            url: self.browser_download_url,
            size: self.size,
            sha256,
        })
    }
}

impl Version {
    /// Of this program.
    pub fn ours() -> Self {
        let version = env!("CARGO_PKG_VERSION").parse();
        version.expect("`just bump` writes only such versions")
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

impl FromStr for Version {
    type Err = ();

    /// `0.2.0`, or `v0.2.0` as in a tag.
    fn from_str(text: &str) -> Result<Self, ()> {
        let number = |part: &str| {
            // `parse` would take a plus.
            let is_number = part.bytes().all(|byte| byte.is_ascii_digit());
            part.parse().ok().filter(|_| is_number)
        };
        let text = text.strip_prefix('v').unwrap_or(text);
        let numbers: Option<Vec<u32>> = text.split('.').map(number).collect();
        let numbers = numbers.and_then(|numbers| numbers.try_into().ok());
        numbers.map(Self).ok_or(())
    }
}

impl Release {
    /// From the answer of GitHub's API.
    pub fn read(json: &[u8]) -> Result<Self, String> {
        let answer: Answer = serde_json::from_slice(json)
            .map_err(|error| format!("GitHub gave a strange answer: {error}"))?;
        let tag = &answer.tag_name;
        let version = tag
            .parse()
            .map_err(|()| format!("{tag:?} is not a version"))?;
        let page = Some(answer.html_url).filter(|page| page.starts_with(OUR_PAGES));
        let installer = answer.assets.into_iter().find_map(Asset::installer);
        Ok(Self {
            version,
            page: page.unwrap_or_else(|| PAGE.to_owned()),
            installer,
        })
    }
}

/// Only debug builds try the whole way with a server on this PC.
pub(crate) fn is_safe(url: &str) -> bool {
    url.starts_with("https://") || (cfg!(debug_assertions) && url.starts_with("http://"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LATEST: &str = include_str!("../tests/latest.json");

    fn read(text: &str) -> Release {
        Release::read(text.as_bytes()).unwrap()
    }

    #[test]
    fn versions_compare_by_number() {
        let version = |text: &str| text.parse::<Version>().unwrap();
        assert!(version("0.10.0") > version("0.9.9"));
        assert_eq!(version("v1.2.3"), Version([1, 2, 3]));
        assert_eq!(version("1.2.3").to_string(), "1.2.3");
        assert_eq!(Version::ours().to_string(), env!("CARGO_PKG_VERSION"));
        for text in [
            "",
            "x",
            "v1.2",
            "1.2.3-rc1",
            "1.2.3.4",
            "1.+2.3",
            "vv1.2.3",
            "1.2.99999999999",
        ] {
            assert!(text.parse::<Version>().is_err(), "{text}");
        }
    }

    #[test]
    fn an_answer_of_github_is_read() {
        let release = read(LATEST);
        assert_eq!(release.version, Version([0, 1, 0]));
        assert!(release.page.ends_with("/releases/tag/v0.1.0"));
        let installer = release.installer.unwrap();
        assert_eq!(installer.size, 10_617_246);
        assert!(installer.url.ends_with("-setup.exe"));
        assert!(installer.sha256.starts_with("26968d5a") && installer.sha256.len() == 64);
        for text in ["", "<html>", "{}", &LATEST.replace("v0.1.0\"", "nightly\"")] {
            assert!(Release::read(text.as_bytes()).is_err(), "{text}");
        }
    }

    #[test]
    fn an_installer_that_cannot_be_checked_is_left_out() {
        for (from, to) in [
            ("sha256:26968d5a", "sha256:26968d5"),
            ("sha256:26968d5a", "sha256:zz968d5a"),
            ("sha256:26968d5a", "md5:26968d5a"),
            ("10617246", "99999999999"),
            (
                "https://github.com/LilConsul/lil-rusty-screen/releases/download",
                "ftp://x",
            ),
            ("-setup.exe\",\n      \"size", "-other.exe\",\n      \"size"),
            (
                "\"digest\": \"sha256:26968d5a",
                "\"other\": \"sha256:26968d5a",
            ),
        ] {
            let text = LATEST.replace("\r\n", "\n");
            assert!(text.contains(from), "{from}");
            assert_eq!(read(&text.replace(from, to)).installer, None, "{to}");
        }
    }

    #[test]
    fn a_strange_page_is_replaced() {
        let page = "https://github.com/LilConsul/lil-rusty-screen/releases/tag/v0.1.0";
        for strange in [
            "file:///C:/x.exe",
            "https://github.com/LilConsul/lil-rusty-screen.evil",
        ] {
            assert_eq!(read(&LATEST.replace(page, strange)).page, PAGE);
        }
    }
}
