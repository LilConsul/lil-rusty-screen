//! Gets the installer and starts it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};
use std::{fs, io};

use crate::release::is_safe;
use crate::{Installer, web};

const FOLDER: &str = "lil-rusty-screen-update-";
/// Our own names: that of the release is not trusted.
const SETUP: &str = "setup.exe";
const LOG: &str = "setup.log";
const OLD: Duration = Duration::from_secs(24 * 60 * 60);

/// Whether the installer can replace `program`. It knows only the programs that it installed, and
/// starts them with the usual folder for the user's files.
pub fn can_install(program: &Path, is_users_folder: bool) -> bool {
    let Some(folder) = program.parent() else {
        return false;
    };
    let is_uninstaller = |name: &str| name.starts_with("unins") && name.ends_with(".exe");
    let is_installed = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .any(|file| file.file_name().to_str().is_some_and(is_uninstaller));
    is_users_folder && is_installed && !folder.join("portable.txt").exists()
}

/// Downloads the installer into a new folder in `temp`. Only a whole one is written.
pub fn fetch(
    installer: &Installer,
    temp: &Path,
    progress: &mut dyn FnMut(usize),
) -> Result<PathBuf, String> {
    let Installer { url, size, sha256 } = installer;
    if !is_safe(url) {
        return Err(format!("{url}: not a safe address"));
    }
    let content = web::download(url, *size, progress).map_err(|problem| problem.text)?;
    if content.len() != *size || web::sha256(&content) != *sha256 {
        return Err("the download is damaged".into());
    }
    let folder = temp.join(format!("{FOLDER}{}", std::process::id()));
    let setup = folder.join(SETUP);
    let written = fs::create_dir_all(&folder).and_then(|()| fs::write(&setup, content));
    written.map_err(|error| {
        let _ = fs::remove_dir_all(&folder);
        format!("{}: {error}", setup.display())
    })?;
    Ok(setup)
}

/// Starts the installer without questions. It opens `editor` at the end, also after a failure.
pub fn start(setup: &Path, editor: Option<&Path>) -> io::Result<()> {
    let argument = |name: &str, path: &Path| {
        let mut argument = OsString::from(name);
        argument.push(path);
        argument
    };
    let mut command = Command::new(setup);
    command
        .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART"])
        .arg(argument("/LOG=", &setup.with_file_name(LOG)))
        .args(editor.map(|editor| argument("/EDITOR=", editor)))
        // It outlives this program.
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command.spawn().map(|_| ())
}

/// Removes the downloads of earlier updates. The last one stays for a day, with its log.
pub fn forget_old(temp: &Path, now: SystemTime) {
    let folders = fs::read_dir(temp).into_iter().flatten().flatten();
    for folder in folders {
        let is_ours = folder.file_name().to_string_lossy().starts_with(FOLDER);
        let changed = folder.metadata().and_then(|data| data.modified());
        let age = changed.map(|changed| now.duration_since(changed).unwrap_or_default());
        if is_ours && age.is_ok_and(|age| age >= OLD) {
            let _ = fs::remove_dir_all(folder.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{Folder, serve, serve_part};

    fn installer(url: String, content: &[u8]) -> Installer {
        Installer {
            url,
            size: content.len(),
            sha256: web::sha256(content),
        }
    }

    fn is_empty(folder: &Folder) -> bool {
        fs::read_dir(&folder.0).unwrap().next().is_none()
    }

    #[test]
    fn a_good_installer_is_written() {
        let folder = Folder::new("good");
        let good = installer(serve("200 OK", "program"), b"program");
        let mut last = 0;
        let file = fetch(&good, &folder.0, &mut |bytes| last = bytes).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"program");
        assert_eq!(last, 7);
        assert!(file.starts_with(&folder.0) && file.ends_with("setup.exe"));
    }

    #[test]
    fn a_wrong_hash_or_size_leaves_no_file() {
        let folder = Folder::new("wrong");
        let get = |installer: &Installer| fetch(installer, &folder.0, &mut |_| {});
        for body in ["pr0gram", "progra", "programs"] {
            assert!(
                get(&installer(serve("200 OK", body), b"program")).is_err(),
                "{body}"
            );
        }
        // The connection breaks.
        let half = serve_part("200 OK", b"prog".into(), 7);
        assert!(get(&installer(half, b"program")).is_err());
        assert!(get(&installer("ftp://a/b".into(), b"program")).is_err());
        assert!(is_empty(&folder));
    }

    #[test]
    fn only_an_installed_program_updates_itself() {
        let folder = Folder::new("installed");
        let program = folder.0.join("lil-rusty-screen-monitor.exe");
        assert!(!can_install(&program, true));
        fs::write(folder.0.join("unins000.exe"), "").unwrap();
        assert!(can_install(&program, true));
        assert!(!can_install(&program, false));
        fs::write(folder.0.join("portable.txt"), "").unwrap();
        assert!(!can_install(&program, true));
    }

    #[test]
    fn old_downloads_are_removed() {
        let folder = Folder::new("old");
        let names = ["lil-rusty-screen-update-1", "other"];
        for name in names {
            fs::create_dir(folder.0.join(name)).unwrap();
            fs::write(folder.0.join(name).join(SETUP), "").unwrap();
        }
        let exist = || names.map(|name| folder.0.join(name).exists());
        forget_old(&folder.0, SystemTime::now());
        assert_eq!(exist(), [true, true]);
        forget_old(&folder.0, SystemTime::now() + 2 * OLD);
        assert_eq!(exist(), [false, true]);
    }
}
