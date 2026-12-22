//! Command-line parsing. Hand-rolled: the program takes three flags.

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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Args {
    /// Output mode.
    pub mode: Mode,
    /// Use the fake collector instead of the real ones.
    pub fake: bool,
    /// Read the GPU power draw in watts (loads NVML, about 20 MB).
    pub gpu_power: bool,
}

/// Usage text shown after a parse error.
pub const USAGE: &str = "\
Usage: lil-rusty-screen [--list | --json] [--fake] [--gpu-power]

  --list   print every sensor with its full id once and exit
  --json   print one snapshot as JSON and exit
  --fake   use simulated sensors instead of real hardware
  --gpu-power  also read the NVIDIA GPU power in watts (loads NVML, ~20 MB more memory)";

/// Parses the arguments that follow the program name.
///
/// # Errors
///
/// Returns a message for an unknown argument or when both `--list` and `--json` are given.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut mode = None;
    let mut fake = false;
    let mut gpu_power = false;
    for arg in args {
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
                gpu_power: false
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
                gpu_power: false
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
}
