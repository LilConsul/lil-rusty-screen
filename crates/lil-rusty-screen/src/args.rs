//! Command-line parsing. Hand-rolled: the program takes a handful of flags.

/// What the program does with the sensor catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Redraw a table of all sensors every second.
    Live,
    /// Print every sensor with its full address once, then exit.
    List,
    /// Print one snapshot as JSON, then exit.
    Json,
}

/// Parsed command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    /// Output mode.
    pub mode: Mode,
    /// Use the fake collector instead of the real ones.
    pub fake: bool,
    /// Read the GPU power draw in watts (loads NVML, about 20 MB).
    pub gpu_power: bool,
    /// Host to also measure latency to.
    pub ping: Option<String>,
}

/// Usage text shown after a parse error.
pub const USAGE: &str = "\
Usage: lil-rusty-screen [--list | --json] [--fake] [--gpu-power] [--ping <host>]

  --list         print every sensor with its full id once and exit
  --json         print one snapshot as JSON and exit
  --fake         use simulated sensors instead of real hardware
  --gpu-power    also read the NVIDIA GPU power in watts (loads NVML, ~20 MB more memory)
  --ping <host>  also measure latency to <host>";

/// Parses the arguments that follow the program name.
///
/// # Errors
///
/// Returns a message for an unknown argument, when both `--list` and `--json` are given,
/// or when `--ping` has no host or is given twice.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut mode = None;
    let mut fake = false;
    let mut gpu_power = false;
    let mut ping = None;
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
            "--ping" => {
                // A flag here means the host was forgotten; no host name starts with `--`.
                let host = args
                    .next()
                    .filter(|host| !host.starts_with("--"))
                    .ok_or("--ping needs a host")?;
                if ping.replace(host).is_some() {
                    return Err("--ping given twice".into());
                }
                continue;
            }
            _ => return Err(format!("unknown argument: {arg}")),
        };
        if mode.replace(requested).is_some() {
            return Err("--list and --json cannot be combined".into());
        }
    }
    Ok(Args {
        mode: mode.unwrap_or(Mode::Live),
        fake,
        gpu_power,
        ping,
    })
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
}
