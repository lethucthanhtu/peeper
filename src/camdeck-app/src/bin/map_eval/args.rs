//! Command line of `map_eval`.

use std::path::PathBuf;

use crate::budget::Scale;

/// What the user asked for.
#[derive(Debug, PartialEq)]
pub enum Command {
    /// Print the usage text.
    Help,
    /// Run the synthetic pipeline for seeds `first .. first + count`.
    Synthetic {
        /// First seed.
        first: u64,
        /// Number of seeds.
        count: u64,
        /// Walkers per yard, when overridden.
        walkers: Option<usize>,
        /// Mean seconds between two walkers starting, when overridden.
        spacing_s: Option<f32>,
        /// Run the yards with a camera mounted on a wall, in a corner or behind a fence instead.
        mount: bool,
    },
    /// Evaluate local clips (not implemented in P0b).
    Clips(PathBuf),
    /// Build a synthetic site with the real helper and check the first-build budget.
    Budget {
        /// How big the site is.
        scale: Scale,
        /// The helper, when not the one beside `map_eval`.
        helper: Option<PathBuf>,
        /// Where to write the JSON report, if anywhere.
        json: Option<PathBuf>,
    },
    /// Run every accuracy gate of ADR-0078 section 5c on the held-out seeds.
    Gates,
    /// Keep `threads` threads busy for `secs` seconds: a synthetic helper-like load.
    Burn {
        /// How long, seconds.
        secs: u64,
        /// How many busy threads, when overridden.
        threads: Option<u32>,
    },
}

/// A command line that cannot be run.
#[derive(Debug, PartialEq, thiserror::Error)]
pub enum ArgsError {
    /// A flag needs a value and none followed.
    #[error("{0} needs a value")]
    MissingValue(String),
    /// A value is not a non-negative number.
    #[error("{flag}: '{value}' is not a valid number")]
    BadNumber {
        /// The flag.
        flag: String,
        /// The text given.
        value: String,
    },
    /// A flag this tool does not know.
    #[error("unknown argument '{0}'")]
    Unknown(String),
    /// `--scale` is neither `full` nor `ci`.
    #[error("--scale: '{0}' is not full or ci")]
    BadScale(String),
    /// No mode was given.
    #[error("give --synthetic <seed>, --gates, --budget, --burn <s> or --clips <folder>")]
    NoMode,
}

/// The usage text.
pub const USAGE: &str = "\
map_eval: evaluate the spatial-map estimators against synthetic truth

usage:
  map_eval --synthetic <seed> [--seeds <n>] [--walkers <n>] [--spacing <s>] [--mount]
  map_eval --gates
  map_eval --budget [--scale full|ci] [--helper <exe>] [--json <file>]
  map_eval --burn <s> [--threads <n>]
  map_eval --clips <folder>        (not implemented in P0b)
  map_eval --help

  --synthetic <seed>  first seed of the synthetic yards
  --seeds <n>         how many seeds to run, seed, seed+1, ... (default 1)
  --walkers <n>       people walking the route per yard (default 120)
  --spacing <s>       mean seconds between two walkers starting (default 150)
  --mount             yards with one camera on a wall, in a corner or behind a fence
  --gates             judge every accuracy gate on the held-out seeds (exit 1 on a FAIL)
  --budget            build a synthetic site with the 3D helper and check the first-build
                      budget (exit 1 when a target is missed)
  --scale <s>         full: 8 cameras, 4 PTZ (default); ci: 3 cameras, 1 PTZ
  --helper <exe>      the helper to run (default: peeper-stitch.exe beside map_eval)
  --json <file>       also write the budget report as JSON
  --burn <s>          synthetic helper-like CPU load for <s> seconds
  --threads <n>       busy threads of --burn (default: the build's 4)";

/// Parses `args` (without the program name).
pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Result<Command, ArgsError> {
    let mut it = args.into_iter();
    let (mut first, mut count, mut walkers, mut spacing_s, mut clips) = (None, 1, None, None, None);
    let mut mount = false;
    let (mut budget, mut scale, mut helper, mut json) = (false, Scale::Full, None, None);
    let (mut burn, mut threads) = (None, None);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--help" | "-h" => return Ok(Command::Help),
            "--synthetic" => first = Some(number(&arg, it.next())?),
            "--seeds" => count = number(&arg, it.next())?,
            "--walkers" => walkers = Some(number::<usize>(&arg, it.next())?),
            "--spacing" => spacing_s = Some(number::<f32>(&arg, it.next())?),
            "--mount" => mount = true,
            "--clips" => clips = Some(PathBuf::from(value(&arg, it.next())?)),
            "--gates" => return Ok(Command::Gates),
            "--budget" => budget = true,
            "--scale" => {
                let name = value(&arg, it.next())?;
                scale = Scale::parse(&name).ok_or(ArgsError::BadScale(name))?;
            }
            "--helper" => helper = Some(PathBuf::from(value(&arg, it.next())?)),
            "--json" => json = Some(PathBuf::from(value(&arg, it.next())?)),
            "--burn" => burn = Some(number(&arg, it.next())?),
            "--threads" => threads = Some(number(&arg, it.next())?),
            _ => return Err(ArgsError::Unknown(arg)),
        }
    }
    if budget {
        return Ok(Command::Budget {
            scale,
            helper,
            json,
        });
    }
    if let Some(secs) = burn {
        return Ok(Command::Burn { secs, threads });
    }
    match (clips, first) {
        (Some(dir), _) => Ok(Command::Clips(dir)),
        (None, Some(first)) => Ok(Command::Synthetic {
            first,
            count: count.max(1),
            walkers,
            spacing_s,
            mount,
        }),
        (None, None) => Err(ArgsError::NoMode),
    }
}

fn value(flag: &str, next: Option<String>) -> Result<String, ArgsError> {
    next.ok_or_else(|| ArgsError::MissingValue(flag.to_owned()))
}

fn number<T: std::str::FromStr>(flag: &str, next: Option<String>) -> Result<T, ArgsError> {
    let text = value(flag, next)?;
    text.parse().map_err(|_| ArgsError::BadNumber {
        flag: flag.to_owned(),
        value: text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Result<Command, ArgsError> {
        parse(args.iter().map(|s| (*s).to_owned()))
    }

    #[test]
    fn synthetic_with_seed_count() {
        assert_eq!(
            run(&["--synthetic", "7", "--seeds", "20"]),
            Ok(Command::Synthetic {
                first: 7,
                count: 20,
                walkers: None,
                spacing_s: None,
                mount: false
            })
        );
        assert_eq!(
            run(&["--synthetic", "1", "--walkers", "30", "--spacing", "90"]),
            Ok(Command::Synthetic {
                first: 1,
                count: 1,
                walkers: Some(30),
                spacing_s: Some(90.0),
                mount: false
            })
        );
        assert!(matches!(
            run(&["--synthetic", "1", "--mount"]),
            Ok(Command::Synthetic { mount: true, .. })
        ));
    }

    #[test]
    fn gates_is_its_own_mode() {
        assert_eq!(run(&["--gates"]), Ok(Command::Gates));
        assert!(USAGE.contains("--gates"));
        assert!(ArgsError::NoMode.to_string().contains("--gates"));
    }

    #[test]
    fn clips_reads_only_the_path() {
        assert_eq!(
            run(&["--clips", "some/folder"]),
            Ok(Command::Clips(PathBuf::from("some/folder")))
        );
    }

    #[test]
    fn budget_and_burn() {
        assert_eq!(
            run(&["--budget"]),
            Ok(Command::Budget {
                scale: Scale::Full,
                helper: None,
                json: None
            })
        );
        assert_eq!(
            run(&[
                "--budget", "--scale", "ci", "--helper", "h.exe", "--json", "r.json"
            ]),
            Ok(Command::Budget {
                scale: Scale::Ci,
                helper: Some(PathBuf::from("h.exe")),
                json: Some(PathBuf::from("r.json"))
            })
        );
        assert_eq!(
            run(&["--burn", "70", "--threads", "2"]),
            Ok(Command::Burn {
                secs: 70,
                threads: Some(2)
            })
        );
        assert_eq!(
            run(&["--budget", "--scale", "huge"]),
            Err(ArgsError::BadScale("huge".into()))
        );
    }

    #[test]
    fn bad_input_is_an_error() {
        assert_eq!(run(&[]), Err(ArgsError::NoMode));
        assert_eq!(
            run(&["--seeds"]),
            Err(ArgsError::MissingValue("--seeds".into()))
        );
        assert!(matches!(
            run(&["--synthetic", "x"]),
            Err(ArgsError::BadNumber { .. })
        ));
        assert_eq!(run(&["--nope"]), Err(ArgsError::Unknown("--nope".into())));
    }
}
