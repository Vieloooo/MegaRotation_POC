pub mod force_suite;
mod governance;
mod hub;
mod l1;
mod m4;
mod m5;
pub(crate) mod profile;
mod public;
pub mod resume_suite;
mod worker;

use poc_types::domain::Pid;
use std::{fmt::Debug, path::{Path, PathBuf}};

type M1Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn problem(text: impl Into<String>) -> Box<dyn std::error::Error> {
    std::io::Error::other(text.into()).into()
}

fn checked<T>(result: std::result::Result<T, impl Debug>) -> M1Result<T> {
    result.map_err(|error| problem(format!("{error:?}")))
}

fn check(value: bool, message: impl Into<String>) -> M1Result<()> {
    if value { Ok(()) } else { Err(problem(message)) }
}

pub fn run_m4_driver(args:&[String])->M1Result<()> {m4::run_driver(args)}

pub fn run(args: &[String]) -> M1Result<()> {
    match args {
        [mode, scenario_flag, scenario, root_flag, root, output_flag, output]
            if matches!(mode.as_str(), "--resume-suite" | "--resume-suite-upstream-probe" | "--resume-suite-delivery-probe")
                && scenario_flag == "--scenario" && root_flag == "--input-root" && output_flag == "--output" =>
        {
            let root = Path::new(root);
            let input = resume_suite::config::BoundInput::load(Path::new(scenario), root)?;
            let input = resume_suite::runtime::UpstreamRun::load(input, root, mode == "--resume-suite-upstream-probe", mode == "--resume-suite-delivery-probe")?;
            tokio::runtime::Builder::new_current_thread().enable_all().build()?
                .block_on(hub::run_resume_upstream(PathBuf::from(output), input))
        }
        [mode, output_flag, output] if mode == "--resume-suite-native-probe" && output_flag == "--output" => {
            tokio::runtime::Builder::new_current_thread().enable_all().build()?
                .block_on(hub::run_resume_probe(PathBuf::from(output)))
        }
        [mode, scenario_flag, scenario, root_flag, root, output_flag, output]
            if mode == "--resume-suite-check" && scenario_flag == "--scenario"
                && root_flag == "--input-root" && output_flag == "--output" =>
        {
            let input = resume_suite::config::BoundInput::load(Path::new(scenario), Path::new(root))?;
            resume_suite::config::check_receipt(&input, Path::new(output))
        }
        [mode, scenario_flag, scenario, root_flag, root, manifest_flag, manifest, output_flag, output]
            if mode == "--resume-suite-check-native" && scenario_flag == "--scenario"
                && root_flag == "--input-root" && manifest_flag == "--material-manifest"
                && output_flag == "--output" =>
        {
            let root = Path::new(root);
            let input = resume_suite::config::BoundInput::load(Path::new(scenario), root)?;
            resume_suite::runtime::native_material_receipt(&input, root, Path::new(manifest), Path::new(output))
        }
        [mode, profile_flag, profile, output_flag, output]
            if mode == "--force-suite-export" && profile_flag == "--profile" && output_flag == "--output" =>
        {
            force_suite::config::export(Path::new(profile), Path::new(output))
        }
        [mode, scenario_flag, scenario, root_flag, root, output_flag, output]
            if matches!(mode.as_str(), "--force-suite" | "--force-suite-check")
                && scenario_flag == "--scenario" && root_flag == "--input-root" && output_flag == "--output" =>
        {
            let bound = force_suite::config::RunInput::load(Path::new(scenario), Path::new(root))?;
            if mode == "--force-suite-check" {
                force_suite::config::check_receipt(&bound, Path::new(output))
            } else {
                tokio::runtime::Builder::new_current_thread().enable_all().build()?
                    .block_on(hub::run_suite(PathBuf::from(output), bound, PathBuf::from(root)))
            }
        }
        [mode, seed_flag, seed, output_flag, output]
            if mode == "--force-suite-two-cid" && seed_flag == "--seed" && seed == "42"
                && output_flag == "--output" =>
        {
            force_suite::runtime::two_cid(PathBuf::from(output), false)
        }
        [mode, seed_flag, seed, output_flag, output]
            if mode == "--force-suite-two-cid-lease" && seed_flag == "--seed" && seed == "42"
                && output_flag == "--output" =>
        {
            force_suite::runtime::two_cid(PathBuf::from(output), true)
        }
        [mode, pid, output, expected]
            if matches!(mode.as_str(), "--force-suite-long-worker" | worker::N64_WORKER_MODE) =>
        {
            worker::run_force_suite_long(
                Pid::new(pid.parse()?)?,
                PathBuf::from(output),
                serde_json::from_str(expected)?,
                mode == worker::N64_WORKER_MODE,
            )?;
            Ok(())
        }
        [mode, pid, output] if mode == "--force-suite-worker" => {
            worker::run_force_suite(Pid::new(pid.parse()?)?, PathBuf::from(output))?;
            Ok(())
        }
        [mode, pid, output] if matches!(mode.as_str(), "--worker" | "--auto-force-worker") => {
            let pid = Pid::new(pid.parse()?)?;
            worker::run(pid, PathBuf::from(output), mode == "--auto-force-worker")?;
            Ok(())
        }
        [seed_flag, seed, output_flag, output]
            if seed_flag == "--seed" && seed == "42" && output_flag == "--output" =>
        {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(hub::run(PathBuf::from(output), false, 0, None,false,None))
        }
        [mode, seed_flag, seed, output_flag, output, pause_flag, pause_ms]
            if mode == "--healthy-force" && seed_flag == "--seed" && seed == "42"
                && output_flag == "--output" && pause_flag == "--wall-pause-ms" =>
        {
            let pause_ms = pause_ms.parse::<u64>()?;
            check(pause_ms <= 60_000, "wall pause must be at most 60 seconds")?;
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(hub::run(PathBuf::from(output), true, pause_ms, None,false,None))
        }
        [mode, scenario, seed_flag, seed, output_flag, output, pause_flag, pause_ms]
            if mode == "--auto-force" && seed_flag == "--seed" && seed == "42"
                && output_flag == "--output" && pause_flag == "--wall-pause-ms" =>
        {
            let pause_ms = pause_ms.parse::<u64>()?;
            check(pause_ms <= 60_000, "wall pause must be at most 60 seconds")?;
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(hub::run(PathBuf::from(output), true, pause_ms, Some(governance::Scenario::parse(scenario)?),false,None))
        }
        [mode,seed_flag,seed,output_flag,output,pause_flag,pause_ms]
            if mode=="--preset-resume" && seed_flag=="--seed" && seed=="42"
                && output_flag=="--output" && pause_flag=="--wall-pause-ms" => {
            let pause_ms=pause_ms.parse::<u64>()?;
            check(pause_ms<=60_000,"wall pause must be at most 60 seconds")?;
            tokio::runtime::Builder::new_current_thread().enable_all().build()?
                .block_on(hub::run(PathBuf::from(output),true,pause_ms,None,true,None))
        }
        [mode, scenario, seed_flag, seed, output_flag, output, pause_flag, pause_ms]
            if mode == "--auto-resume" && seed_flag == "--seed" && seed == "42"
                && output_flag == "--output" && pause_flag == "--wall-pause-ms" =>
        {
            let pause_ms = pause_ms.parse::<u64>()?;
            check(pause_ms <= 60_000, "wall pause must be at most 60 seconds")?;
            tokio::runtime::Builder::new_current_thread().enable_all().build()?
                .block_on(hub::run(PathBuf::from(output), true, pause_ms, None, true,
                    Some(m5::Mode::parse(scenario)?)))
        }
        _ => Err(problem("usage: m1-smoke --seed 42 --output NEW_DIRECTORY or m1-smoke --healthy-force --seed 42 --output NEW_DIRECTORY --wall-pause-ms N")),
    }
}
