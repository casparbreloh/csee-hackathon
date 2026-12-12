use carry::{Agent, Change, Cue, Decision, Model, Observation, Surface, memory::Memory};
use serde::de::{Deserializer, Error, MapAccess, Visitor};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fmt, io,
};

const USAGE: &str = "Usage: eval [--infer LABEL] [--trace] [--langfuse] FILE.jsonl";
const INVALID: &str = "Invalid evaluation data";
type Values = BTreeMap<String, String>;
type Trial = (Agent, Snapshot, Vec<Change>);

#[derive(Deserialize, Serialize)]
#[serde(untagged)]
enum Member {
    Text(String),
    Object(Record),
    List(Vec<Record>),
}

#[derive(Default, Serialize)]
struct Record(BTreeMap<String, Member>);

impl<'de> Deserialize<'de> for Record {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_map(Self::default())
    }
}

impl<'de> Visitor<'de> for Record {
    type Value = Self;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(INVALID)
    }
    fn visit_map<M: MapAccess<'de>>(mut self, mut map: M) -> Result<Self, M::Error> {
        while let Some((key, value)) = map.next_entry::<String, Member>()? {
            if key.is_empty()
                || key.trim() != key
                || matches!(&value, Member::Text(s) if s.trim() != s)
                || self.0.insert(key, value).is_some()
            {
                return Err(M::Error::custom(INVALID));
            }
        }
        if self.0.is_empty() {
            return Err(M::Error::custom(INVALID));
        }
        Ok(self)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    id: String,
    scope: String,
    examples: Vec<Example>,
    item: String,
    facts: Values,
    fields: Values,
    expected: Vec<Change>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Example {
    item: String,
    facts: Values,
    changes: Vec<Change>,
}

struct Snapshot(Observation);

impl Surface for Snapshot {
    fn read(&mut self) -> io::Result<Observation> {
        Ok(self.0.clone())
    }

    fn write(&mut self, _: carry::Approved<'_>) -> io::Result<()> {
        Err(io::ErrorKind::PermissionDenied.into())
    }
}

fn edits(changes: &[Change]) -> bool {
    let mut keys = BTreeSet::new();
    changes
        .iter()
        .all(|c| !c.field.is_empty() && !c.value.is_empty() && keys.insert(&c.field))
}

fn batch(input: &str, label: Option<&str>) -> Option<Vec<Trial>> {
    let mut ids = BTreeSet::new();
    let mut rows = vec![];
    for line in input.lines() {
        let data: Record = serde_json::from_str(line).ok()?;
        let row: Case = serde_json::from_value(json!(data)).ok()?;
        if row.id.is_empty()
            || !ids.insert(row.id)
            || row.item.is_empty()
            || row.examples.is_empty()
            || label.is_some_and(|name| {
                !row.facts.contains_key(name)
                    || row.examples.iter().any(|e| !e.facts.contains_key(name))
            })
            || row.facts.values().any(String::is_empty)
            || !edits(&row.expected)
        {
            return None;
        }
        let mut memory = Memory::default();
        for ex in row.examples {
            if !edits(&ex.changes) {
                return None;
            }
            memory
                .remember(&row.scope, &ex.item, &ex.facts, &ex.changes)
                .ok()?;
        }
        let snapshot = Snapshot(Observation {
            scope: row.scope,
            item: row.item,
            revision: "focus".into(),
            facts: row.facts,
            fields: row.fields,
        });
        rows.push((Agent::new(memory), snapshot, row.expected));
    }
    (!rows.is_empty()).then_some(rows)
}

async fn run() -> Result<(), &'static str> {
    let mut args = env::args_os().skip(1);
    let mut label = None;
    let mut export = false;
    let mut detail = false;
    let mut file = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--infer") if label.is_none() => {
                label = Some(
                    args.next()
                        .and_then(|v| v.into_string().ok())
                        .ok_or(USAGE)?,
                )
            }
            Some("--langfuse") if !export => export = true,
            Some("--trace") if !detail => detail = true,
            _ if file.is_none() && !arg.as_encoded_bytes().starts_with(b"-") => file = Some(arg),
            _ => return Err(USAGE),
        }
    }
    let input = tokio::fs::read_to_string(file.ok_or(USAGE)?)
        .await
        .map_err(|_| INVALID)?;
    let rows = batch(&input, label.as_deref()).ok_or(INVALID)?;
    let model = label.as_deref().map(Model::from_env).transpose()?;
    if export && env::var_os("LANGFUSE_BASE_URL").is_none() {
        return Err("Invalid Langfuse settings");
    }
    let total = rows.len();
    let (mut useful, mut hits, mut quiet_hits, mut interruptions, mut errors) = (0, 0, 0, 0, 0);
    let mut times = Vec::with_capacity(total);
    let mut calls = 0;
    for (mut agent, snapshot, expected) in rows {
        if let Some(model) = &model {
            agent = agent.with_model(model.clone());
        }
        let decision = agent.consider(snapshot, Cue::Focus).await;
        let quiet = expected.is_empty();
        let correct = match &decision {
            Decision::Offer(review) => review.changes() == expected,
            Decision::Quiet(_) => quiet,
            Decision::Failed(_) => false,
        };
        let interrupted = quiet && matches!(decision, Decision::Offer(_));
        useful += usize::from(!quiet);
        hits += usize::from(correct && !quiet);
        quiet_hits += usize::from(correct && quiet);
        interruptions += usize::from(interrupted);
        errors += usize::from(matches!(decision, Decision::Failed(_)));
        let mut trace = decision.into_trace();
        trace.evaluate(correct, quiet.then_some(interrupted));
        calls += usize::from(trace.model_called());
        if detail {
            eprintln!("{}", trace.json())
        }
        let ms = trace.json()["decision_ms"]
            .as_f64()
            .ok_or("Missing decision time")?;
        times.push(ms);
        if export {
            trace.export_if_configured().await?;
        }
    }
    times.sort_unstable_by(f64::total_cmp);
    let percentile = |p: usize| times[(p * total).div_ceil(100) - 1];
    let report = json!({
        "model_calls":calls,"cases": total, "correct": hits + quiet_hits, "interruptions": interruptions, "errors": errors,
        "useful": {"hits": hits, "total": useful}, "quiet": {"hits": quiet_hits, "total": total - useful},
        "p50_ms": percentile(50), "p95_ms": percentile(95)
    });
    println!("{report}");
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    if let Err(message) = run().await {
        eprintln!("{message}");
        std::process::exit(2);
    }
}
