use super::{Result, keyframes::WindowShots};
use carry_observation::{
    changes::{ChangeConfig, ChangeEvent, Presence},
    demonstrations::{Keyframes, Limits, NoKeyframes, Recorded, Recorder, Store, log},
    live_source::{LiveSource, WatchConfig},
    request_profiles::RequestProfiles,
};
use std::{
    env, io,
    path::PathBuf,
    time::{Duration, Instant},
};

pub(super) fn enabled() -> bool {
    env::var_os("CARRY_DEMONSTRATIONS").is_some_and(|value| value != "0" && !value.is_empty())
}

pub(super) fn store() -> Result<Store> {
    let dir = env::var_os("CARRY_DEMONSTRATIONS_DIR")
        .map(PathBuf::from)
        .or_else(Store::default_dir)
        .ok_or("Set CARRY_DEMONSTRATIONS_DIR to a folder for demonstrations")?;
    Ok(Store::open(dir, Limits::default())?)
}

pub(super) fn recorder(config: ChangeConfig) -> Result<Recorder<WindowShots>> {
    let store = store()?;
    println!("Demonstrations: recording into {}", store.dir().display());
    Ok(Recorder::new(store, config, WindowShots)?)
}

pub(super) fn note<K: Keyframes>(
    recorder: &mut Recorder<K>,
    changes: &[ChangeEvent],
    presences: &[Presence],
) {
    match recorder.record(changes, presences) {
        Ok(outcomes) => {
            for outcome in outcomes {
                describe(recorder, &outcome);
            }
        }
        Err(error) => println!("Demonstrations: could not record · {error}"),
    }
}

fn describe<K: Keyframes>(recorder: &Recorder<K>, outcome: &Recorded) {
    let (case, step, verb) = match outcome {
        Recorded::Added { case, step } => (case, *step, "step"),
        Recorded::Merged { case, step } => (case, *step, "updated step"),
        Recorded::Reverted { case } => {
            println!("Demonstrations: {case} · reverted a step");
            return;
        }
        Recorded::Skipped(why) => {
            println!("Demonstrations: skipped · {why:?}");
            return;
        }
    };
    let Some(found) = recorder.cases().iter().find(|found| found.id == *case) else {
        return;
    };
    let framed = if found.steps[step].keyframe.is_some() {
        "keyframe"
    } else {
        "no keyframe"
    };
    println!(
        "Demonstrations: {case} {verb} {} · {} · {framed}",
        step + 1,
        found.steps[step].line()
    );
}

pub(super) fn record(seconds: u64) -> Result<()> {
    let root = env::var_os("CARRY_FILE_ROOT")
        .or_else(|| env::var_os("HOME"))
        .map(PathBuf::from)
        .ok_or("Set CARRY_FILE_ROOT")?;
    let config = ChangeConfig::new().with_file_root(&root);
    let mut recorder = recorder(config.clone())?;
    let watch = WatchConfig::new(RequestProfiles::default()).with_changes(config);
    let source = LiveSource::capture(watch, false)?;
    println!("Demonstrations: watching for {seconds} s");
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < deadline {
        let mut changes: Vec<ChangeEvent> = source
            .recv_change_timeout(Duration::from_millis(150))
            .into_iter()
            .collect();
        changes.extend(std::iter::from_fn(|| source.try_recv_change()));
        let presences: Vec<Presence> = std::iter::from_fn(|| source.try_recv_presence()).collect();
        if !changes.is_empty() || !presences.is_empty() {
            note(&mut recorder, &changes, &presences);
        }
    }
    drop(source);
    show(false)
}

pub(super) fn show(as_log: bool) -> Result<()> {
    let recorder = Recorder::new(store()?, ChangeConfig::new(), NoKeyframes)?;
    if as_log {
        log::write(recorder.cases(), io::stdout().lock())?;
        return Ok(());
    }
    for case in recorder.cases() {
        println!(
            "Case {} · {} · {} steps",
            case.id,
            case.item,
            case.steps.len()
        );
        for (index, line) in case.plan().iter().enumerate() {
            let frame = recorder
                .store()
                .keyframe_path(case, index)
                .map(|path| format!(" · {}", path.display()))
                .unwrap_or_default();
            println!("  {}. {line}{frame}", index + 1);
        }
    }
    Ok(())
}
