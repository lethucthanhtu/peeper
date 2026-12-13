//! `map_eval`: runs the spatial-map estimators over fully synthetic yards and prints how far
//! their results are from the truth. Nothing here re-implements tracking, zones, transits or
//! stories: the real `Tracker`, `StoryEngine`, `solve_poses`, `calib` and `grid` do the work.

mod args;
mod budget;
mod calibrate;
mod cues;
mod evidence;
mod gates;
mod geo_metrics;
mod mount_eval;
mod noise;
mod owner_answers;
mod pose;
mod report;
mod scenario;
mod story_metrics;
mod story_run;

use std::process::ExitCode;

use args::{Command, USAGE};
use camdeck_geo::synth::Mounting;
use geo_metrics::PoseInput;
use report::SeedReport;
use scenario::{Config, DEFAULT_SPACING_S, Scenario};

/// Walkers per yard unless `--walkers` says otherwise.
const DEFAULT_WALKERS: usize = 120;

/// Runs the whole pipeline for one seed and returns its metrics.
fn evaluate_seed(seed: u64, config: &Config) -> SeedReport {
    let scenario = Scenario::new(seed, config);
    let calibs = calibrate::calibrate(&scenario.yard);
    let run = story_run::run(&scenario, false);
    let oracle = evidence::oracle_handoffs(&run);
    let engine = evidence::engine_handoffs(&run);
    let looked = story_run::run(&scenario, true);
    let looked_engine = evidence::engine_handoffs(&looked);
    let cams: Vec<_> = calibs.iter().map(|c| c.camera).collect();

    let mut report = SeedReport::default();
    story_metrics::push_rows(&mut report, &run, &oracle, scenario.hours());
    geo_metrics::push_calibration(&mut report, &calibs);
    geo_metrics::push_pose(
        &mut report,
        &PoseInput {
            seed,
            yard: &scenario.yard,
            scenario: &scenario,
            run: &run,
            cams: &cams,
            engine: &engine,
            oracle: &oracle,
            looked: &looked,
            looked_engine: &looked_engine,
        },
    );
    report
}

/// Runs the mounted yards of seeds `first .. first + count` and prints one table per mounting.
fn print_mounted(first: u64, count: u64, config: &Config) {
    println!(
        "map_eval mounted cameras: seeds {first}..{} ({count}), {} walkers per yard",
        first + count - 1,
        config.walkers
    );
    for how in Mounting::ALL {
        let reports: Vec<SeedReport> = (first..first + count)
            .map(|seed| mount_eval::evaluate(seed, how, config))
            .collect();
        println!("\n=== mounted camera: {} ===", how.name());
        print!("{}", report::table(&reports));
    }
}

fn main() -> ExitCode {
    match args::parse(std::env::args().skip(1)) {
        Ok(Command::Help) => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Ok(Command::Budget {
            scale,
            helper,
            json,
        }) => budget::main(scale, helper, json.as_deref()),
        Ok(Command::Gates) => gates::run(),
        Ok(Command::Burn { secs, threads }) => budget::main_burn(secs, threads),
        Ok(Command::Clips(_)) => {
            eprintln!("clips mode not implemented in P0b");
            ExitCode::from(2)
        }
        Ok(Command::Synthetic {
            first,
            count,
            walkers,
            spacing_s,
            mount,
        }) => {
            let config = Config::new(
                walkers.unwrap_or(DEFAULT_WALKERS),
                spacing_s.unwrap_or(DEFAULT_SPACING_S),
            );
            if mount {
                print_mounted(first, count, &config);
                return ExitCode::SUCCESS;
            }
            let reports: Vec<SeedReport> = (first..first + count)
                .map(|seed| evaluate_seed(seed, &config))
                .collect();
            println!(
                "map_eval synthetic: seeds {first}..{} ({count}), {} walkers per yard, {} s apart on average",
                first + count - 1,
                config.walkers,
                config.secs / config.walkers as f32 / 2.0
            );
            print!("{}", report::table(&reports));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("map_eval: {e}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eval_is_deterministic_for_seed() {
        let config = Config::new(6, DEFAULT_SPACING_S);
        let a = evaluate_seed(3, &config);
        let b = evaluate_seed(3, &config);
        assert!(!a.metrics().is_empty());
        assert_eq!(a, b);
    }
}
