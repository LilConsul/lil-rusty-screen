//! From a theme and settings to what the drawing loop needs.

use std::io;
use std::path::{Path, PathBuf};

use lrs_control::{Config, Problem};
use lrs_lcd::{Display, Model, Size};
use lrs_sensors::collectors::fake::Fake;
use lrs_sensors::{Collector, Options, default_collectors, needs_gpu_watts, only_for};
use lrs_theme::{Scene, Theme, ThemeError};

/// How to reach a display.
pub struct Link {
    pub model: &'static Model,
    /// `None` finds it.
    pub port: Option<String>,
    pub landscape: bool,
}

impl Link {
    pub fn is_same(&self, other: &Self) -> bool {
        std::ptr::eq(self.model, other.model)
            && self.port == other.port
            && self.landscape == other.landscape
    }
}

/// The names that `model` in `config.toml` may have.
pub fn model_names() -> Vec<&'static str> {
    lrs_lcd::models().iter().map(|model| model.name).collect()
}

pub fn load(folder: &Path, config: &Config) -> Result<(Link, Scene), Problem> {
    let theme = Theme::load(folder, &system_fonts()).map_err(problem)?;
    prepare(theme, config)
}

/// Like [`load`], but with `text` in the place of the folder's `theme.toml`.
pub fn load_text(text: &str, folder: &Path, config: &Config) -> Result<(Link, Scene), Problem> {
    let theme = Theme::parse(text, folder, &system_fonts()).map_err(problem)?;
    prepare(theme, config)
}

fn problem(error: ThemeError) -> Problem {
    Problem {
        file: Some(error.file().to_owned()),
        line: error.line(),
        message: error.reason().to_owned(),
    }
}

fn prepare(theme: Theme, config: &Config) -> Result<(Link, Scene), Problem> {
    let models = lrs_lcd::models();
    let wanted = config.model.as_deref();
    let models = match models.iter().find(|model| Some(model.name) == wanted) {
        Some(model) => std::slice::from_ref(model),
        None => models,
    };
    let model = choose(
        models,
        theme.size,
        |model| model.info.size,
        |model| matches!(model.find(), Ok(Some(_))),
    )?;
    let scene = Scene::new(theme, model.info).map_err(problem)?;
    let link = Link {
        model,
        port: config.port.clone(),
        landscape: scene.landscape(),
    };
    Ok((link, scene))
}

/// Those that `scene` needs. NVML is among them only for a theme with watts, or with `gpu_power`.
pub fn collectors(
    config: &Config,
    scene: &Scene,
    fake: bool,
    gpu_power: bool,
) -> Vec<Box<dyn Collector>> {
    if fake {
        return vec![Box::new(Fake::new())];
    }
    let mut options = Options::default();
    options.gpu_power_watts = gpu_power || needs_gpu_watts(scene.sensors());
    options.ping_target = config.ping.clone();
    only_for(default_collectors(&options), scene.sensors())
}

pub struct Connected {
    pub display: Box<dyn Display>,
    pub port: String,
}

pub fn connect(link: &Link, brightness: u8) -> io::Result<Connected> {
    let port = match &link.port {
        Some(port) => port.clone(),
        None => link.model.find()?.ok_or(io::ErrorKind::NotFound)?,
    };
    let mut display = link
        .model
        .open(&port, link.landscape)
        .map_err(|err| explain_busy(err, &port))?;
    display.set_brightness(brightness)?;
    display.set_screen(true)?;
    Ok(Connected { display, port })
}

pub fn missing_warning(missing: &[&str]) -> Option<String> {
    (!missing.is_empty()).then(|| format!("warning: no such sensor: {}", missing.join(", ")))
}

fn explain_busy(error: io::Error, port: &str) -> io::Error {
    match error.kind() {
        kind @ io::ErrorKind::PermissionDenied => io::Error::new(
            kind,
            format!("{port} is used by another program; another monitor may be running"),
        ),
        _ => error,
    }
}

fn system_fonts() -> PathBuf {
    let windows = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    Path::new(&windows).join("Fonts")
}

/// The first connected model that the theme fits, else the first that it fits.
fn choose<T>(
    models: &[T],
    theme: Size,
    size: impl Fn(&T) -> Size,
    connected: impl Fn(&T) -> bool,
) -> Result<&T, String> {
    let turned = Size {
        width: theme.height,
        height: theme.width,
    };
    let mut fitting = models
        .iter()
        .filter(|model| [theme, turned].contains(&size(model)));
    let first = fitting.clone().next();
    fitting
        .find(|model| connected(model))
        .or(first)
        .ok_or_else(|| {
            let name = |size: Size| format!("{}x{}", size.width, size.height);
            let mut supported: Vec<_> = models.iter().map(|model| name(size(model))).collect();
            supported.dedup();
            format!(
                "the theme is {}, but the supported displays are {}",
                name(theme),
                supported.join(", ")
            )
        })
}

#[cfg(test)]
mod tests {
    use lrs_sensors::Snapshot;

    use super::*;

    fn default_theme() -> Scene {
        let theme = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../themes/default");
        load(&theme, &Config::default()).unwrap().1
    }

    #[test]
    fn default_theme_needs_three_collectors() {
        let names = |fake| -> Vec<&'static str> {
            let collectors = collectors(&Config::default(), &default_theme(), fake, false);
            collectors.iter().map(|c| c.name()).collect()
        };
        assert_eq!(names(true), ["fake"]);
        assert_eq!(names(false), ["cpu", "memory", "gpu"]);
    }

    #[test]
    fn missing_sensors_are_one_warning() {
        let snapshot = Snapshot::default();
        let message = missing_warning(&default_theme().missing(&snapshot)).unwrap();
        assert!(message.contains("cpu/load/total") && message.contains("memory/total"));
    }

    #[test]
    fn busy_port_is_named() {
        let error = explain_busy(io::ErrorKind::PermissionDenied.into(), "COM7");
        assert_eq!(
            error.to_string(),
            "COM7 is used by another program; another monitor may be running"
        );
        let other = explain_busy(io::ErrorKind::TimedOut.into(), "COM7");
        assert_eq!(other.kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn model_choice() {
        let size = |width, height| Size { width, height };
        let models = [
            (size(100, 200), true),
            (size(320, 480), false),
            (size(320, 480), true),
        ];
        let chosen = |models: &[(Size, bool)], theme| {
            choose(models, theme, |model| model.0, |model| model.1).copied()
        };
        assert_eq!(chosen(&models, size(320, 480)), Ok(models[2]));
        assert_eq!(chosen(&models, size(480, 320)), Ok(models[2]));
        assert_eq!(chosen(&models[..2], size(320, 480)), Ok(models[1]));
        assert_eq!(
            chosen(&models, size(10, 20)).unwrap_err(),
            "the theme is 10x20, but the supported displays are 100x200, 320x480"
        );
    }

    #[test]
    fn a_named_model_must_fit_the_theme() {
        let folder = std::env::temp_dir().join(format!("lrs-setup-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let write = |size: &str| {
            let toml = format!("name = \"T\"\nsize = {size}\nbackground = \"#000000\"\n");
            std::fs::write(folder.join("theme.toml"), toml).unwrap();
        };
        let config = Config {
            model: Some(lrs_lcd::models()[0].name.into()),
            port: Some("COM9".into()),
            ..Config::default()
        };
        write("[480, 320]");
        let (link, _) = load(&folder, &config).unwrap();
        assert!(link.landscape);
        assert_eq!(link.port.as_deref(), Some("COM9"));
        write("[10, 20]");
        let error = load(&folder, &config).err().unwrap().to_string();
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(
            error,
            "the theme is 10x20, but the supported displays are 320x480"
        );
    }

    #[test]
    fn a_link_is_the_same_only_in_every_part() {
        let link = |port: Option<&str>, landscape| Link {
            model: &lrs_lcd::models()[0],
            port: port.map(Into::into),
            landscape,
        };
        assert!(link(None, false).is_same(&link(None, false)));
        assert!(!link(None, false).is_same(&link(None, true)));
        assert!(!link(None, false).is_same(&link(Some("COM3"), false)));
    }

    #[test]
    fn a_theme_with_watts_loads_nvml() {
        let variant = |id: &str, gpu_power| {
            let toml = format!(
                "name = \"T\"\nsize = [320, 480]\nbackground = \"#000000\"\n[[element]]\n\
                 type = \"bar\"\nsensor = \"{id}\"\nat = [0, 0]\nsize = [9, 9]\ncolor = \"#ffffff\""
            );
            let nowhere = Path::new("");
            let theme = Theme::parse(&toml, nowhere, nowhere).unwrap();
            let scene = Scene::new(theme, lrs_lcd::models()[0].info).unwrap();
            let collectors = collectors(&Config::default(), &scene, false, gpu_power);
            assert_eq!(collectors.len(), 1);
            collectors[0].variant().to_owned()
        };
        let plain = variant("gpu0/load/total", false);
        assert_ne!(variant("gpu0/power/draw", false), plain);
        assert_ne!(variant("gpu0/load/total", true), plain);
    }
}
