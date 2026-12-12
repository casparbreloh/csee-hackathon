use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::capture::AppIdentity;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct NamedSignal {
    pub name: String,
    pub value: Option<SignalValue>,
    pub source_app: AppIdentity,
    pub observation_id: String,
    pub observed_at_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum SignalValue {
    Text(String),
    Integer(i64),
    Boolean(bool),
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScopedSnapshot {
    pub source_app: AppIdentity,
    pub window_title: Option<String>,
    pub observation_id: String,
    pub observed_at_ms: u64,
    pub complete: bool,
    pub nodes: Vec<SnapshotNode>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotNode {
    pub role: String,
    pub label: Option<String>,
    pub value: Option<String>,
    #[serde(default)]
    pub children: Vec<Self>,
}

#[derive(Debug)]
pub struct AppProfiles(Vec<SignalProfile>);

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileFile {
    version: u32,
    signals: Vec<SignalProfile>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SignalProfile {
    name: String,
    bundle_id: String,
    window_title: String,
    path: Vec<Selector>,
    extract: Extraction,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selector {
    role: String,
    label: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Extraction {
    #[serde(rename = "type")]
    value_type: ValueType,
    prefix: Option<String>,
    suffix: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ValueType {
    Text,
    Integer,
    Boolean,
}

impl AppProfiles {
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let file: ProfileFile = serde_json::from_str(json)?;
        if file.version != 1 {
            return Err(serde::de::Error::custom("unsupported app profile version"));
        }
        if file.signals.is_empty() {
            return Err(serde::de::Error::custom(
                "profile signals must not be empty",
            ));
        }
        let mut names = HashSet::new();
        for profile in &file.signals {
            profile.validate()?;
            if !names.insert(&profile.name) {
                return Err(serde::de::Error::custom(format!(
                    "duplicate signal name: {}",
                    profile.name
                )));
            }
        }
        Ok(Self(file.signals))
    }

    pub fn extract(&self, snapshot: &ScopedSnapshot) -> Vec<NamedSignal> {
        self.0
            .iter()
            .filter(|profile| snapshot.source_app.bundle_id.as_ref() == Some(&profile.bundle_id))
            .map(|profile| NamedSignal {
                name: profile.name.clone(),
                value: profile.read(snapshot),
                source_app: snapshot.source_app.clone(),
                observation_id: snapshot.observation_id.clone(),
                observed_at_ms: snapshot.observed_at_ms,
            })
            .collect()
    }
}

impl SignalProfile {
    fn validate(&self) -> Result<(), serde_json::Error> {
        for (field, value) in [
            ("name", &self.name),
            ("bundle_id", &self.bundle_id),
            ("window_title", &self.window_title),
        ] {
            if value.trim().is_empty() {
                return Err(serde::de::Error::custom(format!(
                    "{field} must not be blank"
                )));
            }
        }
        if self.path.is_empty()
            || self.path.iter().any(|selector| {
                selector.role.trim().is_empty()
                    || selector
                        .label
                        .as_ref()
                        .is_some_and(|label| label.trim().is_empty())
            })
        {
            return Err(serde::de::Error::custom(format!(
                "signal {} requires a nonempty path with nonblank roles and labels",
                self.name
            )));
        }
        Ok(())
    }

    fn read(&self, snapshot: &ScopedSnapshot) -> Option<SignalValue> {
        if !snapshot.complete || snapshot.window_title.as_ref() != Some(&self.window_title) {
            return None;
        }
        let mut nodes = &snapshot.nodes[..];
        let mut selected = None;
        for selector in &self.path {
            let node = selector.unique_match(nodes)?;
            selected = Some(node);
            nodes = &node.children;
        }
        self.extract.parse(selected?.value.as_deref()?)
    }
}

impl Selector {
    fn unique_match<'a>(&self, nodes: &'a [SnapshotNode]) -> Option<&'a SnapshotNode> {
        let mut matches = nodes.iter().filter(|node| {
            node.role == self.role
                && self
                    .label
                    .as_ref()
                    .is_none_or(|label| node.label.as_ref() == Some(label))
        });
        let node = matches.next()?;
        matches.next().is_none().then_some(node)
    }
}

impl Extraction {
    fn parse(&self, raw: &str) -> Option<SignalValue> {
        let value = raw.strip_prefix(self.prefix.as_deref().unwrap_or(""))?;
        let value = value.strip_suffix(self.suffix.as_deref().unwrap_or(""))?;
        if value.trim().is_empty() {
            return None;
        }
        match self.value_type {
            ValueType::Text => Some(SignalValue::Text(value.to_owned())),
            ValueType::Integer => value.parse().ok().map(SignalValue::Integer),
            ValueType::Boolean => value.parse().ok().map(SignalValue::Boolean),
        }
    }
}
