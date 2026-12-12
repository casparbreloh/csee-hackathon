use carry_agent::Request;
use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SampleFile {
    pub name: String,
    pub content: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Example {
    pub item: String,
    pub activity: String,
    pub queue: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub sheet: String,
    pub table: String,
    pub widths: Vec<u32>,
    pub rows: Vec<Vec<String>>,
    pub item: String,
    pub fact: String,
    pub column: String,
    pub queue: String,
    pub destinations: Vec<String>,
    pub file: SampleFile,
    pub example: Example,
}

static P104: LazyLock<Sample> = LazyLock::new(|| {
    Sample::from_json(include_bytes!("../fixtures/p104-sample.json"))
        .unwrap_or_else(|error| panic!("the P-104 sample fixture is invalid: {error}"))
});

pub fn p104() -> &'static Sample {
    &P104
}

fn letter(index: usize) -> Option<char> {
    u8::try_from(index)
        .ok()
        .filter(|index| *index < 26)
        .map(|index| char::from(b'A' + index))
}

impl Sample {
    pub fn from_json(bytes: &[u8]) -> serde_json::Result<Self> {
        serde_json::from_slice(bytes)
    }

    fn row(&self) -> Option<usize> {
        self.rows
            .iter()
            .skip(1)
            .position(|row| row.first() == Some(&self.item))
            .map(|index| index + 1)
    }

    fn index(&self, header: &str) -> Option<usize> {
        self.rows.first()?.iter().position(|name| name == header)
    }

    fn cell(&self, header: &str) -> Option<String> {
        let row = self.row()?;
        Some(format!("{}{}", letter(self.index(header)?)?, row + 1))
    }

    pub fn trigger(&self) -> Option<String> {
        self.cell(&self.fact)
    }

    pub fn target(&self) -> Option<String> {
        self.cell(&self.column)
    }

    pub fn with(&self, value: &str) -> Vec<Vec<String>> {
        let mut rows = self.rows.clone();
        if let (Some(row), Some(column)) = (self.row(), self.index(&self.column))
            && let Some(cell) = rows[row].get_mut(column)
        {
            *cell = value.to_owned();
        }
        rows
    }

    pub fn fact_of(&self, grid: &[Vec<String>]) -> Option<String> {
        grid.get(self.row()?)?.get(self.index(&self.fact)?).cloned()
    }

    pub fn history(&self) -> Vec<(String, Request)> {
        let (Some(item), Some(fact), Some(column)) =
            (self.row(), self.index(&self.fact), self.index(&self.column))
        else {
            return Vec::new();
        };
        self.rows
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(index, _)| *index != item)
            .filter_map(|(_, row)| {
                let queue = row.get(column).filter(|queue| !queue.is_empty())?;
                Some((
                    row.get(fact)?.clone(),
                    Request {
                        id: row.first()?.clone(),
                        queue: queue.clone(),
                    },
                ))
            })
            .collect()
    }
}
