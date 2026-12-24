use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Live,
    List,
    Json,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    pub mode: Mode,
    pub fake: bool,
    /// Loads NVML, about 20 MB.
    pub gpu_power: bool,
    pub ping: Option<String>,
    pub display: Option<DisplayArgs>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayArgs {
    pub task: Task,
    pub port: Option<String>,
    pub brightness: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Task {
    Theme {
        folder: PathBuf,
        preview: Option<PathBuf>,
        keep_on: bool,
        no_shift: bool,
    },
    Refresh(Duration),
}

pub const USAGE: &str = "\
Usage: lil-rusty-screen [--list | --json] [--fake] [--gpu-power] [--ping <host>]
       lil-rusty-screen --theme <folder> [--port <COMx>] [--brightness <0-100>]
                        [--keep-on] [--no-shift] [--preview <file.png>]
                        [--fake] [--gpu-power] [--ping <host>]
       lil-rusty-screen --refresh <minutes> [--port <COMx>] [--brightness <0-100>]

  --list                print every sensor with its full id once and exit
  --json                print one snapshot as JSON and exit
  --fake                use simulated sensors instead of real hardware
  --gpu-power           also read the NVIDIA GPU power in watts (loads NVML, ~20 MB more memory)
  --ping <host>         also measure latency to <host>
  --theme <folder>      show a theme on the display
  --port <COMx>         the display's serial port, found by itself by default
  --brightness <0-100>  display brightness, 20 by default
  --keep-on             leave the display on while Windows sleeps, is locked or turns its monitors off
  --no-shift            do not move the picture a little every few minutes against image retention
  --preview <file.png>  write one frame of the theme to a file and exit; needs no display
  --refresh <minutes>   cycle colors on the display to fade traces of an old picture

--theme takes what is not given here from %APPDATA%\\lil-rusty-screen\\config.toml";

pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut mode = None;
    let mut fake = false;
    let mut gpu_power = false;
    let mut keep_on = false;
    let mut no_shift = false;
    let mut ping = None;
    let mut theme = None;
    let mut port = None;
    let mut brightness = None;
    let mut preview = None;
    let mut refresh = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let requested = match arg.as_str() {
            "--list" => Mode::List,
            "--json" => Mode::Json,
            "--fake" => {
                fake = true;
                continue;
            }
            "--gpu-power" => {
                gpu_power = true;
                continue;
            }
            "--keep-on" => {
                keep_on = true;
                continue;
            }
            "--no-shift" => {
                no_shift = true;
                continue;
            }
            "--ping" => {
                set(&mut ping, &arg, args.next(), "a host")?;
                continue;
            }
            "--theme" => {
                set(&mut theme, &arg, args.next(), "a folder")?;
                continue;
            }
            "--port" => {
                set(&mut port, &arg, args.next(), "a port name")?;
                continue;
            }
            "--brightness" => {
                set(&mut brightness, &arg, args.next(), "a number")?;
                continue;
            }
            "--preview" => {
                set(&mut preview, &arg, args.next(), "a file name")?;
                continue;
            }
            "--refresh" => {
                set(&mut refresh, &arg, args.next(), "a number of minutes")?;
                continue;
            }
            _ => return Err(format!("unknown argument: {arg}")),
        };
        if mode.replace(requested).is_some() {
            return Err("--list and --json cannot be combined".into());
        }
    }
    let brightness = brightness
        .map(|text| match text.parse() {
            Ok(percent @ 0..=100) => Ok(percent),
            _ => Err(format!(
                "--brightness needs a number from 0 to 100, not {text}"
            )),
        })
        .transpose()?;
    let refresh = refresh
        .map(|text| match text.parse() {
            Ok(minutes @ 1..=1440) => Ok(Duration::from_secs(minutes * 60)),
            _ => Err(format!(
                "--refresh needs a number of minutes from 1 to 1440, not {text}"
            )),
        })
        .transpose()?;
    if keep_on && theme.is_none() {
        return Err("--keep-on needs --theme".into());
    }
    if no_shift && theme.is_none() {
        return Err("--no-shift needs --theme".into());
    }
    let task = match (theme, refresh) {
        (Some(_), Some(_)) => return Err("--refresh cannot be combined with --theme".into()),
        (Some(_), None) if mode.is_some() => {
            return Err("--theme cannot be combined with --list or --json".into());
        }
        (None, Some(_)) if mode.is_some() || preview.is_some() => {
            return Err("--refresh cannot be combined with --list, --json or --preview".into());
        }
        (Some(folder), None) => Some(Task::Theme {
            folder: folder.into(),
            preview: preview.clone().map(PathBuf::from),
            keep_on,
            no_shift,
        }),
        (None, Some(duration)) => Some(Task::Refresh(duration)),
        (None, None) => None,
    };
    let display = match task {
        Some(task) => Some(DisplayArgs {
            task,
            port,
            brightness,
        }),
        None => {
            let orphan = [
                ("--port", port.is_some()),
                ("--brightness", brightness.is_some()),
                ("--preview", preview.is_some()),
            ]
            .into_iter()
            .find(|&(_, given)| given);
            if let Some((flag, _)) = orphan {
                return Err(format!("{flag} needs --theme"));
            }
            None
        }
    };
    Ok(Args {
        mode: mode.unwrap_or(Mode::Live),
        fake,
        gpu_power,
        ping,
        display,
    })
}

fn set(
    slot: &mut Option<String>,
    flag: &str,
    value: Option<String>,
    what: &str,
) -> Result<(), String> {
    // A flag here means the value was forgotten; no expected value starts with `--`.
    let value = value
        .filter(|value| !value.starts_with("--"))
        .ok_or_else(|| format!("{flag} needs {what}"))?;
    match slot.replace(value) {
        Some(_) => Err(format!("{flag} given twice")),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_args_is_live() {
        assert_eq!(
            parse(Vec::<String>::new()).unwrap(),
            Args {
                mode: Mode::Live,
                fake: false,
                gpu_power: false,
                ping: None,
                display: None,
            }
        );
    }

    #[test]
    fn list_and_fake() {
        assert_eq!(
            parse(["--list".into(), "--fake".into()]).unwrap(),
            Args {
                mode: Mode::List,
                fake: true,
                gpu_power: false,
                ping: None,
                display: None,
            }
        );
    }

    #[test]
    fn gpu_power_is_opt_in() {
        assert!(parse(["--gpu-power".into()]).unwrap().gpu_power);
    }

    #[test]
    fn json() {
        assert_eq!(parse(["--json".into()]).unwrap().mode, Mode::Json);
    }

    #[test]
    fn unknown_flag_is_an_error() {
        assert!(parse(["--nope".into()]).unwrap_err().contains("--nope"));
    }

    #[test]
    fn two_modes_is_an_error() {
        assert!(parse(["--list".into(), "--json".into()]).is_err());
    }

    #[test]
    fn ping_takes_a_host() {
        let args = parse(["--ping".into(), "1.1.1.1".into()]).unwrap();
        assert_eq!(args.ping.as_deref(), Some("1.1.1.1"));
        assert_eq!(args.mode, Mode::Live);
        let args = parse(["--list".into(), "--ping".into(), "a".into()]).unwrap();
        assert_eq!((args.mode, args.ping.as_deref()), (Mode::List, Some("a")));
    }

    #[test]
    fn ping_without_a_host_is_an_error() {
        assert_eq!(parse(["--ping".into()]).unwrap_err(), "--ping needs a host");
        let args = ["--ping", "--list"].map(String::from);
        assert_eq!(parse(args).unwrap_err(), "--ping needs a host");
    }

    #[test]
    fn ping_twice_is_an_error() {
        let args = ["--ping", "a", "--ping", "b"].map(String::from);
        assert_eq!(parse(args).unwrap_err(), "--ping given twice");
    }

    fn parsed(args: &[&str]) -> Result<Args, String> {
        parse(args.iter().map(|&arg| arg.to_owned()))
    }

    #[test]
    fn theme_has_defaults() {
        assert_eq!(
            parsed(&["--theme", "x"]).unwrap().display,
            Some(DisplayArgs {
                task: Task::Theme {
                    folder: "x".into(),
                    preview: None,
                    keep_on: false,
                    no_shift: false,
                },
                port: None,
                brightness: None,
            })
        );
    }

    #[test]
    fn every_display_flag_is_parsed() {
        let args = parsed(&[
            "--port",
            "COM7",
            "--brightness",
            "100",
            "--preview",
            "a.png",
            "--keep-on",
            "--no-shift",
            "--theme",
            "x",
        ]);
        assert_eq!(
            args.unwrap().display,
            Some(DisplayArgs {
                task: Task::Theme {
                    folder: "x".into(),
                    preview: Some("a.png".into()),
                    keep_on: true,
                    no_shift: true,
                },
                port: Some("COM7".into()),
                brightness: Some(100),
            })
        );
    }

    #[test]
    fn theme_excludes_the_console_modes() {
        for mode in ["--list", "--json"] {
            let error = parsed(&["--theme", "x", mode]).unwrap_err();
            assert_eq!(error, "--theme cannot be combined with --list or --json");
        }
    }

    #[test]
    fn display_flags_need_a_theme() {
        for flag in ["--keep-on", "--no-shift"] {
            for args in [&[flag][..], &[flag, "--refresh", "1"]] {
                assert_eq!(parsed(args).unwrap_err(), format!("{flag} needs --theme"));
            }
        }
        for (flag, value) in [
            ("--port", "COM7"),
            ("--brightness", "5"),
            ("--preview", "a"),
        ] {
            let error = parsed(&[flag, value]).unwrap_err();
            assert_eq!(error, format!("{flag} needs --theme"));
        }
    }

    #[test]
    fn repeated_or_incomplete_display_flags_are_errors() {
        for flag in [
            "--theme",
            "--port",
            "--brightness",
            "--preview",
            "--refresh",
        ] {
            let error = parsed(&[flag, "1", flag, "1"]).unwrap_err();
            assert_eq!(error, format!("{flag} given twice"));
            for args in [&[flag][..], &[flag, "--fake"]] {
                let error = parsed(args).unwrap_err();
                assert!(error.starts_with(&format!("{flag} needs")), "{error}");
            }
        }
    }

    #[test]
    fn refresh_takes_minutes() {
        let args = parsed(&["--refresh", "30", "--port", "COM7"]).unwrap();
        let expected = DisplayArgs {
            task: Task::Refresh(Duration::from_secs(1800)),
            port: Some("COM7".into()),
            brightness: None,
        };
        assert_eq!(args.display, Some(expected));
        for value in ["0", "1441", "-1", "x"] {
            assert!(parsed(&["--refresh", value]).is_err());
        }
    }

    #[test]
    fn refresh_excludes_the_other_modes() {
        for other in [
            &["--theme", "x"][..],
            &["--preview", "a.png"],
            &["--list"],
            &["--json"],
        ] {
            let error = parsed(&[&["--refresh", "1"], other].concat()).unwrap_err();
            assert!(error.starts_with("--refresh cannot"), "{error}");
        }
    }

    #[test]
    fn brightness_is_a_percentage() {
        for value in ["101", "x", "-1"] {
            assert!(parsed(&["--theme", "x", "--brightness", value]).is_err());
        }
    }
}
