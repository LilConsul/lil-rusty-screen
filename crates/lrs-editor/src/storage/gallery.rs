//! Themes in repositories on GitHub. A theme gets there without a release, so it may be newer than this
//! program, and it may be from anybody.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::{fs, io};

use lrs_control::Paths;
use rust_i18n::t;
use serde::{Deserialize, Serialize};

use crate::storage::files;
use crate::storage::themes::{self, FILE};
use crate::system::web::{self, Problem};

/// Beside `theme.toml`: where the theme is from, and what its files were then.
pub const ORIGIN: &str = "origin.json";
const THEMES: &str = "themes/";

const MOST_FILES: usize = 64;
const LARGEST_FILE: usize = 8 * 1024 * 1024;
const LARGEST_THEME: usize = 32 * 1024 * 1024;
const LARGEST_LIST: usize = 32 * 1024 * 1024;
/// What a theme needs, and nothing that Windows would run.
const KINDS: [&str; 6] = ["toml", "png", "ttf", "otf", "md", "txt"];

/// On GitHub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    owner: String,
    name: String,
}

impl Repository {
    /// The one of this program.
    pub fn ours() -> Self {
        Self {
            owner: "LilConsul".into(),
            name: "lil-rusty-screen".into(),
        }
    }

    /// From `owner/name` or the address of a page of the repository.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.strip_prefix("https://").unwrap_or(text);
        let is_address = text.starts_with("github.com/") || text.starts_with("www.github.com/");
        let path = if is_address {
            text.split_once('/')?.1
        } else {
            text
        };
        let mut parts = path.trim_end_matches('/').split('/');
        let (owner, name) = (parts.next()?, parts.next()?);
        let name = name.strip_suffix(".git").unwrap_or(name);
        let is_part = |part: &str| {
            let mut chars = part.chars();
            part.len() <= 100
                && part.contains(|c: char| c != '.')
                && chars.all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        };
        let is_whole = is_address || parts.next().is_none();
        (is_whole && is_part(owner) && is_part(name)).then(|| Self {
            owner: owner.to_owned(),
            name: name.to_owned(),
        })
    }

    /// GitHub does not tell letters by their case.
    pub fn is(&self, other: &Self) -> bool {
        self.owner.eq_ignore_ascii_case(&other.owner) && self.name.eq_ignore_ascii_case(&other.name)
    }

    pub fn page(&self) -> String {
        format!("https://github.com/{self}")
    }

    fn list(&self) -> String {
        format!("https://api.github.com/repos/{self}/git/trees/HEAD?recursive=1")
    }

    fn file(&self, path: &str) -> String {
        format!("https://raw.githubusercontent.com/{self}/HEAD/{path}")
    }
}

impl fmt::Display for Repository {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)
    }
}

/// A theme on GitHub.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    pub repository: Repository,
    pub folder: String,
    /// The Git hash and the size of each file, by its path in the folder.
    files: BTreeMap<String, (String, usize)>,
}

impl Listed {
    fn hashes(&self) -> Hashes {
        let files = self.files.iter();
        files
            .map(|(path, (hash, _))| (path.clone(), hash.clone()))
            .collect()
    }

    fn origin(&self) -> Origin {
        Origin {
            repository: self.repository.to_string(),
            folder: self.folder.clone(),
            files: self.hashes(),
        }
    }

    /// What the user can do with it.
    pub fn step(&self, installed: &[Installed]) -> Step {
        let hashes = self.hashes();
        let copies = installed.iter().filter(|theme| match &theme.origin {
            Some(origin) => self.is_origin(origin),
            // Such as the default theme, which comes with the program.
            None => theme.folder == self.folder && theme.files == hashes,
        });
        let (current, old): (Vec<_>, Vec<_>) = copies.partition(|theme| {
            let origin = theme.origin.as_ref();
            origin.is_none_or(|origin| origin.files == hashes)
        });
        if !current.is_empty() {
            Step::Added
        } else if let Some(theme) = old.iter().find(|theme| !theme.is_changed()) {
            Step::Update(theme.folder.clone())
        } else if old.is_empty() {
            Step::Add
        } else {
            Step::AddNewVersion
        }
    }

    fn is_origin(&self, origin: &Origin) -> bool {
        let repository = Repository::parse(&origin.repository);
        origin.folder == self.folder && repository.is_some_and(|theirs| theirs.is(&self.repository))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Add,
    Added,
    /// The theme in this folder is an older version without changes of the user.
    Update(String),
    /// The user changed the older version.
    AddNewVersion,
}

type Hashes = BTreeMap<String, String>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Origin {
    repository: String,
    folder: String,
    files: Hashes,
}

/// A theme of the user.
#[derive(Debug)]
pub struct Installed {
    folder: String,
    origin: Option<Origin>,
    /// As they are now.
    files: Hashes,
}

impl Installed {
    fn read(paths: &Paths, folder: String) -> Self {
        let path = paths.theme(&folder);
        let mut files = Hashes::new();
        // A file that cannot be read is missing, so the theme counts as changed.
        let _ = themes::visit(&path, &mut |file, _| {
            let inside = file.strip_prefix(&path).unwrap_or(file);
            let inside = inside.to_string_lossy().replace('\\', "/");
            if inside != ORIGIN
                && let Ok(content) = fs::read(file)
            {
                files.insert(inside, web::git_hash(&content));
            }
            Ok(())
        });
        Self {
            origin: read_origin(&path),
            folder,
            files,
        }
    }

    fn is_changed(&self) -> bool {
        let origin = self.origin.as_ref();
        origin.is_none_or(|origin| origin.files != self.files)
    }
}

/// Reads all files of all themes.
pub fn installed(paths: &Paths) -> Vec<Installed> {
    let themes = themes::scan(paths).into_iter();
    themes
        .map(|(folder, _)| Installed::read(paths, folder))
        .collect()
}

fn read_origin(folder: &Path) -> Option<Origin> {
    serde_json::from_slice(&fs::read(folder.join(ORIGIN)).ok()?).ok()
}

/// Downloads the file at an address, but not more than so many bytes.
pub type Fetch = Arc<dyn Fn(&str, usize) -> Result<Vec<u8>, Problem> + Send + Sync>;

#[derive(Deserialize)]
struct Tree {
    tree: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    path: String,
    #[serde(rename = "type")]
    kind: String,
    sha: String,
    #[serde(default)]
    size: usize,
}

/// Its functions wait for the network and the disk.
#[derive(Clone)]
pub struct Gallery {
    fetch: Fetch,
    /// For themes that were downloaded before.
    cache: PathBuf,
}

impl Gallery {
    pub fn of_github() -> Self {
        let cache = std::env::temp_dir().join("lil-rusty-screen").join("themes");
        Self::new(Arc::new(web::get), cache)
    }

    pub fn new(fetch: Fetch, cache: PathBuf) -> Self {
        Self { fetch, cache }
    }

    /// The themes in the folder `themes` of the repository.
    pub fn list(&self, repository: &Repository) -> Result<Vec<Listed>, String> {
        let answer = (self.fetch)(&repository.list(), LARGEST_LIST);
        let answer = answer.map_err(|problem| match problem.status {
            Some(404) => t!("gallery.no-repository", name = repository).into_owned(),
            Some(403 | 429) => t!("gallery.too-often").into_owned(),
            _ => problem.text,
        })?;
        let tree: Tree =
            serde_json::from_slice(&answer).map_err(|error| format!("{repository}: {error}"))?;
        let mut found = BTreeMap::<String, BTreeMap<_, _>>::new();
        for node in tree.tree.into_iter().filter(|node| node.kind == "blob") {
            let inside = node.path.strip_prefix(THEMES);
            if let Some((folder, path)) = inside.and_then(|inside| inside.split_once('/'))
                && is_name(folder)
                && is_wanted(path)
            {
                let files = found.entry(folder.to_owned()).or_default();
                files.insert(path.to_owned(), (node.sha, node.size));
            }
        }
        let themes = found.into_iter();
        Ok(themes
            .filter(|(_, files)| files.contains_key(FILE))
            .map(|(folder, files)| Listed {
                repository: repository.clone(),
                folder,
                files,
            })
            .collect())
    }

    /// The folder with the files of the theme, whether they fit this program or not.
    pub fn download(&self, theme: &Listed) -> Result<PathBuf, String> {
        let Repository { owner, name } = &theme.repository;
        let parent = self.cache.join(owner).join(name);
        let folder = parent.join(&theme.folder);
        let origin = theme.origin();
        if read_origin(&folder).as_ref() == Some(&origin) {
            return Ok(folder);
        }
        let sizes = theme.files.values().map(|&(_, size)| size);
        if theme.files.len() > MOST_FILES
            || sizes.clone().any(|size| size > LARGEST_FILE)
            || sizes.sum::<usize>() > LARGEST_THEME
        {
            return Err(t!("gallery.too-large").into_owned());
        }
        let mut contents = Vec::new();
        for (path, (hash, size)) in &theme.files {
            let address = format!("{THEMES}{}/{path}", theme.folder);
            let content = (self.fetch)(&theme.repository.file(&address), LARGEST_FILE);
            let content = content.map_err(|problem| problem.text)?;
            // GitHub keeps files for some minutes, so one may be from before a change.
            if content.len() != *size || web::git_hash(&content) != *hash {
                return Err(t!("gallery.changing").into_owned());
            }
            contents.push((path, content));
        }
        let draft = parent.join(format!("{}.{}.tmp", theme.folder, std::process::id()));
        let written = || -> io::Result<()> {
            for (path, content) in contents {
                write(&draft.join(path), &content)?;
            }
            fs::write(draft.join(ORIGIN), to_json(&origin))?;
            remove(&folder)?;
            fs::rename(&draft, &folder)
        };
        written().map_err(|error| {
            let _ = fs::remove_dir_all(&draft);
            format!("{}: {error}", folder.display())
        })?;
        Ok(folder)
    }

    /// Adds the whole theme or nothing, and returns the name of its new folder.
    pub fn add(&self, paths: &Paths, theme: &Listed) -> Result<String, String> {
        let from = self.checked(theme)?;
        themes::new_folder(paths, &theme.folder, |to| {
            for path in theme.files.keys() {
                write(&to.join(path), &fs::read(from.join(path))?)?;
            }
            fs::write(to.join(ORIGIN), to_json(&theme.origin()))
        })
    }

    /// Replaces the theme in `folder`, unless the user has changed it.
    pub fn update(&self, paths: &Paths, theme: &Listed, folder: &str) -> Result<(), String> {
        let from = self.checked(theme)?;
        // Now, and not when the page was drawn.
        let old = Installed::read(paths, folder.to_owned());
        if old.is_changed() || !old.origin.is_some_and(|origin| theme.is_origin(&origin)) {
            return Err(t!("gallery.was-changed").into_owned());
        }
        let to = paths.theme(folder);
        let replaced = || -> io::Result<()> {
            // The theme itself is the last one, so that it finds its new pictures.
            let (last, others): (Vec<_>, Vec<_>) =
                theme.files.keys().partition(|path| *path == FILE);
            for path in others.into_iter().chain(last) {
                let content = fs::read(from.join(path))?;
                let file = to.join(path);
                if let Some(parent) = file.parent() {
                    fs::create_dir_all(parent)?;
                }
                files::replace(&file, &content)?;
            }
            files::replace(&to.join(ORIGIN), to_json(&theme.origin()).as_bytes())?;
            for path in old
                .files
                .keys()
                .filter(|path| !theme.files.contains_key(*path))
            {
                fs::remove_file(to.join(path))?;
            }
            Ok(())
        };
        replaced().map_err(|error| format!("{}: {error}", to.display()))
    }

    /// Like `download`, but only if this program can show the theme.
    fn checked(&self, theme: &Listed) -> Result<PathBuf, String> {
        let folder = self.download(theme)?;
        themes::draw(&folder, &Default::default())?;
        Ok(folder)
    }
}

fn to_json(origin: &Origin) -> String {
    serde_json::to_string_pretty(origin).expect("texts always become JSON")
}

fn write(file: &Path, content: &[u8]) -> io::Result<()> {
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(file, content)
}

fn remove(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Whether the file is taken; `path` is in the folder of a theme.
fn is_wanted(path: &str) -> bool {
    let kind = path.rsplit_once('.').map(|(_, kind)| kind.to_lowercase());
    kind.is_some_and(|kind| KINDS.contains(&&*kind)) && path.split('/').all(is_name)
}

/// Whether it names a file or a folder on every computer, and nothing outside.
fn is_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let is_port = |port| {
        let number = stem.strip_prefix(port).unwrap_or_default();
        number.len() == 1
    };
    name.len() <= 100
        && !stem.is_empty()
        && !name.ends_with('.')
        // None that an address would have to hide.
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        && !["con", "prn", "aux", "nul"].contains(&&*stem)
        && !is_port("com")
        && !is_port("lpt")
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::tests::{Folder, theme_text};

    /// GitHub in memory, and a cache.
    pub struct GitHub {
        files: Arc<Mutex<BTreeMap<String, Vec<u8>>>>,
        asked: Arc<Mutex<Vec<String>>>,
        pub cache: Folder,
    }

    impl GitHub {
        pub fn new(test: &str) -> Self {
            Self {
                files: Arc::default(),
                asked: Arc::default(),
                cache: Folder::new(&format!("{test}-cache")),
            }
        }

        /// Puts these files, and only them, into the repository.
        pub fn put(&self, repository: &Repository, contents: &[(&str, &str)]) {
            let nodes = contents.iter().map(|(path, content)| {
                let (sha, size) = (web::git_hash(content.as_bytes()), content.len());
                serde_json::json!({ "path": path, "type": "blob", "sha": sha, "size": size })
            });
            let folder = serde_json::json!({ "path": "themes", "type": "tree", "sha": "" });
            let nodes: Vec<_> = nodes.chain([folder]).collect();
            let list = serde_json::json!({ "sha": "", "tree": nodes, "truncated": false });
            let mut files = self.files.lock().unwrap();
            let start = repository.file("");
            files.retain(|address, _| !address.starts_with(&start));
            files.insert(repository.list(), list.to_string().into_bytes());
            for (path, content) in contents {
                files.insert(repository.file(path), content.as_bytes().into());
            }
        }

        fn change(&self, address: String, content: Option<&str>) {
            let mut files = self.files.lock().unwrap();
            match content {
                Some(content) => files.insert(address, content.into()),
                None => files.remove(&address),
            };
        }

        /// How many files were asked for since the last call.
        pub fn asked(&self) -> usize {
            std::mem::take(&mut *self.asked.lock().unwrap()).len()
        }

        pub fn gallery(&self) -> Gallery {
            let (files, asked) = (Arc::clone(&self.files), Arc::clone(&self.asked));
            let fetch = move |address: &str, limit| {
                asked.lock().unwrap().push(address.to_owned());
                let content = files.lock().unwrap().get(address).cloned();
                let content = content.ok_or_else(|| Problem {
                    status: Some(404),
                    text: "404".into(),
                })?;
                assert!(content.len() <= limit);
                Ok(content)
            };
            Gallery::new(Arc::new(fetch), self.cache.path().to_owned())
        }
    }

    struct Rig {
        github: GitHub,
        gallery: Gallery,
        paths: Paths,
        _folder: Folder,
    }

    const TOML: &str = "themes/red/theme.toml";
    const PART: &str = "themes/red/parts/a.png";

    impl Rig {
        fn new(test: &str) -> Self {
            let folder = Folder::new(test);
            let paths = Paths::at(folder.path());
            fs::create_dir_all(paths.themes()).unwrap();
            let github = GitHub::new(test);
            let gallery = github.gallery();
            Self {
                github,
                gallery,
                paths,
                _folder: folder,
            }
        }

        fn put(&self, contents: &[(&str, &str)]) -> Listed {
            self.github.put(&Repository::ours(), contents);
            self.gallery.list(&Repository::ours()).unwrap().remove(0)
        }

        fn step(&self, theme: &Listed) -> Step {
            theme.step(&installed(&self.paths))
        }

        fn read(&self, path: &str) -> String {
            fs::read_to_string(self.paths.themes().join(path)).unwrap()
        }

        fn count(&self) -> usize {
            fs::read_dir(self.paths.themes()).unwrap().count()
        }
    }

    #[test]
    fn a_repository_has_many_ways_to_write_it() {
        for text in [
            "a-b/c.d",
            " https://github.com/a-b/c.d/ ",
            "github.com/a-b/c.d.git",
            "https://www.github.com/a-b/c.d/tree/main/themes",
        ] {
            let found = Repository::parse(text).map(|found| found.to_string());
            assert_eq!(found.as_deref(), Some("a-b/c.d"), "{text}");
        }
        for text in [
            "",
            "a",
            "a/",
            "/a",
            "a/b/c",
            "a/..",
            "../a",
            "a/b?c",
            "a b/c",
            "a/b#c",
            "a\\b/c",
            "https://example.com/a/b",
            "http://github.com/a/b",
        ] {
            assert_eq!(Repository::parse(text), None, "{text}");
        }
        let [small, large] = ["a/b", "A/B"].map(|text| Repository::parse(text).unwrap());
        assert!(small.is(&large) && !small.is(&Repository::ours()));
    }

    #[test]
    fn only_harmless_files_are_taken() {
        for path in ["theme.toml", "fonts/My-font_1.TTF", "a.b.png"] {
            assert!(is_wanted(path), "{path}");
        }
        for path in [
            "../a.png",
            "/a.png",
            "C:/a.png",
            "C:a.png",
            "a\\b.png",
            "a//b.png",
            "./a.png",
            "a.png.",
            "con.png",
            "LPT1.png",
            "nul/a.png",
            "a.exe",
            "a.png:x.png",
            "a b.png",
            "%2e%2e/a.png",
            ".png",
            "a",
            "",
            ORIGIN,
        ] {
            assert!(!is_wanted(path), "{path}");
        }
        let rig = Rig::new("gallery-files");
        let theme = rig.put(&[
            ("theme.toml", ""),
            ("docs/themes/x/theme.toml", ""),
            ("themes/theme.toml", ""),
            ("themes/../theme.toml", ""),
            ("themes/no-theme/a.png", ""),
            (TOML, &theme_text("")),
            ("themes/red/origin.json", "{}"),
            ("themes/red/run.exe", "x"),
            (PART, "picture"),
        ]);
        assert_eq!(
            rig.gallery.list(&Repository::ours()).unwrap(),
            std::slice::from_ref(&theme)
        );
        assert_eq!(theme.folder, "red");
        let files: Vec<_> = theme.files.keys().map(String::as_str).collect();
        assert_eq!(files, ["parts/a.png", FILE]);
    }

    #[test]
    fn a_theme_is_downloaded_once() {
        let rig = Rig::new("gallery-once");
        let theme = rig.put(&[(TOML, &theme_text("")), (PART, "picture")]);
        assert_eq!(rig.github.asked(), 1);
        let folder = rig.gallery.download(&theme).unwrap();
        assert_eq!(rig.github.asked(), 2);
        assert_eq!(rig.gallery.download(&theme).unwrap(), folder);
        assert_eq!(rig.github.asked(), 0);
        let theme = rig.put(&[(TOML, &theme_text(""))]);
        rig.gallery.download(&theme).unwrap();
        assert!(!folder.join("parts").exists());
    }

    #[test]
    fn what_does_not_fit_leaves_nothing() {
        let rig = Rig::new("gallery-bad");
        let theme = rig.put(&[(TOML, &theme_text("")), (PART, "picture")]);
        let part = Repository::ours().file(PART);
        rig.github.change(part.clone(), Some("changed"));
        let error = rig.gallery.add(&rig.paths, &theme).unwrap_err();
        assert!(error.contains("few minutes"), "{error}");
        rig.github.change(part, None);
        assert_eq!(rig.gallery.add(&rig.paths, &theme).unwrap_err(), "404");
        let newer = theme_text("[[element]]\ntype = \"hologram\"\n");
        let theme = rig.put(&[(TOML, &newer)]);
        let error = rig.gallery.add(&rig.paths, &theme).unwrap_err();
        assert!(error.contains("hologram"), "{error}");
        let mut theme = rig.put(&[(TOML, &theme_text(""))]);
        theme.files.get_mut(FILE).unwrap().1 = LARGEST_FILE + 1;
        assert!(rig.gallery.add(&rig.paths, &theme).is_err());
        assert_eq!(rig.count(), 0);
    }

    #[test]
    fn a_strange_answer_is_an_error() {
        let rig = Rig::new("gallery-strange");
        let ours = Repository::ours();
        let error = rig.gallery.list(&ours).unwrap_err();
        assert!(error.contains("LilConsul/lil-rusty-screen"), "{error}");
        rig.github
            .change(ours.list(), Some("<html>Please sign in</html>"));
        assert!(rig.gallery.list(&ours).is_err());
        rig.github.put(&ours, &[]);
        assert_eq!(rig.gallery.list(&ours).unwrap(), []);
    }

    #[test]
    fn an_unchanged_theme_is_updated() {
        let rig = Rig::new("gallery-update");
        let old = rig.put(&[(TOML, &theme_text("")), (PART, "picture")]);
        assert_eq!(rig.step(&old), Step::Add);
        assert_eq!(rig.gallery.add(&rig.paths, &old).unwrap(), "red");
        assert_eq!(rig.step(&old), Step::Added);
        assert_eq!(rig.read("red/parts/a.png"), "picture");
        let text = theme_text("version = \"2\"\n");
        let new = rig.put(&[(TOML, &text), ("themes/red/fonts/b.ttf", "font")]);
        assert_eq!(rig.step(&new), Step::Update("red".into()));
        rig.gallery.update(&rig.paths, &new, "red").unwrap();
        assert_eq!(rig.step(&new), Step::Added);
        assert_eq!(
            (rig.read("red/theme.toml"), rig.read("red/fonts/b.ttf")),
            (text, "font".into())
        );
        assert!(!rig.paths.theme("red").join("parts/a.png").exists());
    }

    #[test]
    fn what_the_user_changed_stays() {
        let rig = Rig::new("gallery-changed");
        let old = rig.put(&[(TOML, &theme_text(""))]);
        rig.gallery.add(&rig.paths, &old).unwrap();
        let new = rig.put(&[(TOML, &theme_text("version = \"2\"\n"))]);
        // Between the look at the card and the click.
        let mine = theme_text("author = \"Me\"\n");
        fs::write(rig.paths.theme("red").join(FILE), &mine).unwrap();
        assert!(rig.gallery.update(&rig.paths, &new, "red").is_err());
        assert_eq!(rig.step(&new), Step::AddNewVersion);
        assert_eq!(rig.gallery.add(&rig.paths, &new).unwrap(), "red-2");
        assert_eq!(rig.read("red/theme.toml"), mine);
        assert_eq!(rig.step(&new), Step::Added);
    }

    #[test]
    fn themes_from_elsewhere_are_not_mixed_up() {
        let rig = Rig::new("gallery-others");
        let text = theme_text("");
        let ours = rig.put(&[(TOML, &text)]);
        // The one that comes with the program has no origin.
        fs::create_dir(rig.paths.theme("red")).unwrap();
        fs::write(rig.paths.theme("red").join(FILE), &text).unwrap();
        assert_eq!(rig.step(&ours), Step::Added);
        fs::write(rig.paths.theme("red").join(FILE), "mine").unwrap();
        assert_eq!(rig.step(&ours), Step::Add);
        rig.gallery.add(&rig.paths, &ours).unwrap();
        let theirs = Listed {
            repository: Repository::parse("a/b").unwrap(),
            ..ours.clone()
        };
        assert_eq!(
            (rig.step(&ours), rig.step(&theirs)),
            (Step::Added, Step::Add)
        );
        assert!(rig.gallery.update(&rig.paths, &ours, "red").is_err());
        assert_eq!(rig.read("red/theme.toml"), "mine");
    }
}
