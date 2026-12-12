use serde::{
    Deserialize, Deserializer, Serialize,
    de::{DeserializeSeed, IntoDeserializer, MapAccess, Visitor, value::MapAccessDeserializer},
};
use std::{fmt, marker::PhantomData};

struct StringTags<A> {
    fields: A,
    tag: bool,
}

impl<'de, A: MapAccess<'de>> MapAccess<'de> for StringTags<A> {
    type Error = A::Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, A::Error> {
        let Some(key) = self.fields.next_key::<String>()? else {
            return Ok(None);
        };
        self.tag = matches!(key.as_str(), "branch" | "kind");
        seed.deserialize(key.into_deserializer()).map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, A::Error> {
        if self.tag {
            seed.deserialize(self.fields.next_value::<String>()?.into_deserializer())
        } else {
            self.fields.next_value_seed(seed)
        }
    }
}

pub(crate) fn object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> Result<T, D::Error> {
    input.deserialize_map(Named::<T, false>(PhantomData))
}

fn tagged<'de, D: Deserializer<'de>, T: Deserialize<'de>>(input: D) -> Result<T, D::Error> {
    input.deserialize_map(Named::<T, true>(PhantomData))
}

struct Named<T, const TAGGED: bool>(PhantomData<T>);

impl<'de, T: Deserialize<'de>, const TAGGED: bool> Visitor<'de> for Named<T, TAGGED> {
    type Value = T;

    fn expecting(&self, out: &mut fmt::Formatter) -> fmt::Result {
        out.write_str("an object with named fields")
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
        if TAGGED {
            T::deserialize(MapAccessDeserializer::new(StringTags {
                fields: map,
                tag: false,
            }))
        } else {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }
}

#[derive(Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
struct Object<T>(#[serde(deserialize_with = "object")] T);

pub(crate) fn objects<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> Result<Vec<T>, D::Error> {
    Ok(Vec::<Object<T>>::deserialize(input)?
        .into_iter()
        .map(|value| value.0)
        .collect())
}

pub(crate) fn edits<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> Result<Vec<T>, D::Error> {
    let values = objects(input)?;
    if values.is_empty() {
        return Err(serde::de::Error::custom("expected at least one edit"));
    }
    Ok(values)
}

fn alternative<'de, D: Deserializer<'de>>(input: D) -> Result<Option<Action>, D::Error> {
    #[derive(Deserialize)]
    struct Alternative(#[serde(deserialize_with = "tagged")] Action);
    Ok(Option::<Alternative>::deserialize(input)?.map(|value| value.0))
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "branch", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Route { item: String, destination: String },
    FollowUp { item: String, date: String },
    Remind { item: String, draft: String },
}

impl Action {
    pub fn item(&self) -> &str {
        match self {
            Action::Route { item, .. }
            | Action::FollowUp { item, .. }
            | Action::Remind { item, .. } => item,
        }
    }

    pub fn title(&self) -> String {
        match self {
            Action::Route { item, destination } => format!("Move {item} to {destination}"),
            Action::FollowUp { item, date } => format!("Schedule follow-up for {item} on {date}"),
            Action::Remind { item, .. } => format!("Draft a reminder for {item}"),
        }
    }
}

fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Cell {
    pub column: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub guessed: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub label: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub guessed: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Target {
    Cells {
        table: String,
        row: String,
        #[serde(deserialize_with = "edits")]
        values: Vec<Cell>,
    },
    Text {
        #[serde(deserialize_with = "edits")]
        fields: Vec<Field>,
    },
    File {
        name: String,
        from: String,
        to: String,
    },
}

impl Target {
    pub fn in_place(&self) -> bool {
        matches!(self, Target::Cells { .. } | Target::Text { .. })
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Target::Cells { .. } => "cells",
            Target::Text { .. } => "text",
            Target::File { .. } => "file",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub app: String,
    pub summary: String,
    #[serde(deserialize_with = "tagged")]
    pub target: Target,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    #[serde(deserialize_with = "tagged")]
    pub action: Action,
    pub reason: String,
    pub runs: usize,
    #[serde(
        default,
        deserialize_with = "alternative",
        skip_serializing_if = "Option::is_none"
    )]
    pub alternative: Option<Action>,
    #[serde(
        default,
        deserialize_with = "objects",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub changes: Vec<Change>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub question: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Proposal {
    Wait {},
    Ask(Question),
    Offer(Plan),
}

impl Proposal {
    pub fn from_json(bytes: &[u8]) -> serde_json::Result<Self> {
        #[derive(Deserialize)]
        struct Scenario {
            expected: Object<Proposal>,
        }
        serde_json::from_slice::<Object<Scenario>>(bytes)
            .map(|scenario| scenario.0.expected.0)
            .or_else(|_| serde_json::from_slice::<Object<Proposal>>(bytes).map(|p| p.0))
    }
}

impl Plan {
    pub fn in_place(&self) -> Option<(&Change, Vec<&Change>)> {
        let ghost = self
            .changes
            .iter()
            .position(|change| change.target.in_place())?;
        let also = self
            .changes
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != ghost)
            .map(|(_, change)| change)
            .collect();
        Some((&self.changes[ghost], also))
    }
}
