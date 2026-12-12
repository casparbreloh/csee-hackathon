use carry_agent::{Matcher, Routine};
use serde_json::json;
use std::{env, error::Error, ffi::OsStr, fs};

fn read(path: &OsStr) -> Result<Routine, Box<dyn Error>> {
    Routine::from_json(&fs::read(path)?).map_err(|_| "Invalid routine JSON".into())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    let (source, fresh) = match args.as_slice() {
        [path] => (path, path),
        [source, fresh] => (source, fresh),
        _ => return Err("Usage: replay_routine ROUTINE.json [RECHECK.json]".into()),
    };
    let routine = read(source)?;
    let output = if let Some(preview) = routine.preview(Matcher::Identity).await?
        && let Some(changes) = preview.changes_at(&read(fresh)?)
    {
        json!({"kind":"offer", "source_id":preview.source_id(), "runs":preview.runs(), "changes":changes})
    } else {
        json!({"kind":"wait"})
    };
    println!("{output}");
    Ok(())
}
