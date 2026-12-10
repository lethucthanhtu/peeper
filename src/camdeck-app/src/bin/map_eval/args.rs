//! Command line of `map_eval`.

use std::path::PathBuf;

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
    /// Neither `--synthetic` nor `--clips` was given.
    #[error("give --synthetic <seed> or --clips <folder>")]
    NoMode,
}

/// The usage text.
pub const USAGE: &str = "\
map_eval: evaluate the spatial-map estimators against synthetic truth

usage:
  map_eval --synthetic <seed> [--seeds <n>] [--walkers <n>] [--spacing <s>] [--mount]
  map_eval --clips <folder>        (not implemented in P0b)
  map_eval --help

  --synthetic <seed>  first seed of the synthetic yards
  --seeds <n>         how many seeds to run, seed, seed+1, ... (default 1)
  --walkers <n>       people walking the route per yard (default 120)
  --spacing <s>       mean seconds between two walkers starting (default 150)
  --mount             yards with one camera on a wall, in a corner or behind a fence";

/// Parses `args` (without the program name).
pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Result<Command, ArgsError> {
    let mut it = args.into_iter();
    let (mut first, mut count, mut walkers, mut spacing_s, mut clips) = (None, 1, None, None, None);
    let mut mount = false;
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--help" | "-h" => return Ok(Command::Help),
            "--synthetic" => first = Some(number(&arg, it.next())?),
            "--seeds" => count = number(&arg, it.next())?,
            "--walkers" => walkers = Some(number::<usize>(&arg, it.next())?),
            "--spacing" => spacing_s = Some(number::<f32>(&arg, it.next())?),
            "--mount" => mount = true,
            "--clips" => clips = Some(PathBuf::from(value(&arg, it.next())?)),
            _ => return Err(ArgsError::Unknown(arg)),
        }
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
    fn clips_reads_only_the_path() {
        assert_eq!(
            run(&["--clips", "some/folder"]),
            Ok(Command::Clips(PathBuf::from("some/folder")))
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
