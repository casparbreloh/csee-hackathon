use carry_trace::recording::{Record, Recording};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    error::Error,
    fs::File,
    io::{self, BufReader},
    path::PathBuf,
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

fn project(recording: Recording) -> Result<Value, Box<dyn Error>> {
    let lossless = recording.is_lossless();
    let Record::Header {
        run_id,
        started_unix_us,
        ..
    } = recording.header
    else {
        return Err("missing Carry trace header".into());
    };
    let run = format!("run:{run_id}");
    let timestamp = |elapsed| {
        OffsetDateTime::from_unix_timestamp_nanos(
            (i128::from(started_unix_us) + i128::from(elapsed)) * 1000,
        )
        .map_err(Box::<dyn Error>::from)?
        .format(&Rfc3339)
        .map_err(Box::<dyn Error>::from)
    };
    let start = timestamp(0)?;
    let mut objects = BTreeMap::new();
    let mut types = BTreeMap::new();
    let mut events = Vec::new();
    for event in recording.events {
        let mut link = |id: &str, kind: &str, role: &str| {
            objects.entry(id.to_owned()).or_insert_with(|| {
                json!({
                    "id": id, "type": kind, "attributes": [], "relationships": []
                })
            });
            json!({"objectId": id, "qualifier": role})
        };
        let mut relationships = vec![link(&run, "carry_run", "run")];
        if let Some(attempt) = event.attempt_id {
            relationships.push(link(
                &format!("attempt:{run_id}:{attempt}"),
                "carry_attempt",
                "attempt",
            ));
        }
        if let Some(cause) = event.cause {
            let observation = |id| format!("observation:{}:{id}", cause.session_id);
            relationships.push(link(
                &observation(&cause.observation_id),
                "observation",
                "trigger",
            ));
            for id in &cause.evidence_event_ids {
                relationships.push(link(&observation(id), "observation", "evidence"));
            }
        }
        let Value::Object(mut fact) = serde_json::to_value(event.fact)? else {
            return Err("unexpected Carry event".into());
        };
        let kind = fact.remove("kind").unwrap();
        let kind = kind.as_str().unwrap();
        let activity = match kind {
            "presentation" => format!(
                "presentation_{}",
                fact.remove("action").unwrap().as_str().unwrap()
            ),
            "effect" => format!("effect_{}", fact.remove("stage").unwrap().as_str().unwrap()),
            _ => kind.to_owned(),
        };
        fact.insert("emitter".to_owned(), json!(event.emitter));
        fact.insert("sequence".to_owned(), json!(event.sequence));
        let attributes = fact
            .iter()
            .map(|(name, value)| json!({"name": name, "value": value}))
            .collect::<Vec<_>>();
        types.entry(activity.clone()).or_insert_with(|| {
            json!({
                "name": activity,
                "attributes": fact.iter().map(|(name, value)| json!({
                    "name": name, "type": if value.is_number() { "integer" } else { "string" },
                })).collect::<Vec<_>>(),
            })
        });
        events.push(json!({
            "id": format!("{run_id}:{}", event.sequence),
            "type": activity,
            "time": timestamp(event.elapsed_us)?,
            "attributes": attributes,
            "relationships": relationships,
        }));
    }
    objects.insert(
        run.clone(),
        json!({
            "id": run, "type": "carry_run", "relationships": [],
            "attributes": [
                {"name": "complete", "time": start, "value": recording.complete},
                {"name": "lossless", "time": start, "value": lossless}
            ]
        }),
    );
    Ok(json!({
        "objectTypes": [
            {"name": "carry_run", "attributes": [{"name": "complete", "type": "boolean"}, {"name": "lossless", "type": "boolean"}]},
            {"name": "carry_attempt", "attributes": []},
            {"name": "observation", "attributes": []}
        ],
        "eventTypes": types.into_values().collect::<Vec<_>>(),
        "objects": objects.into_values().collect::<Vec<_>>(),
        "events": events,
    }))
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let path: PathBuf = args
        .next()
        .ok_or("Usage: carry-trace-ocel <recording.ndjson>")?
        .into();
    if args.next().is_some() {
        return Err("Usage: carry-trace-ocel <recording.ndjson>".into());
    }
    let log = project(Recording::read(BufReader::new(File::open(path)?))?)?;
    serde_json::to_writer_pretty(io::stdout().lock(), &log)?;
    Ok(())
}
