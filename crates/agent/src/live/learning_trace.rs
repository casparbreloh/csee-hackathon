use std::collections::BTreeMap;

use carry_trace::{Attempt, Emitter, Fact, Input, Producer, Source, Watch};

use crate::learn::{Demonstration, History, Learned, Pattern};

pub(super) struct LearningTrace {
    trace: Producer,
    next_key: u64,
    patterns: BTreeMap<Pattern, Detection>,
}

struct Detection {
    key: String,
    examples: Vec<Demonstration>,
    published: Option<Watch>,
}

fn demonstration(index: usize, seen: bool, observation_id: Option<&str>) -> Input {
    let title = match index {
        0 => "First demonstration".into(),
        1 => "Second demonstration".into(),
        _ => format!("Demonstration {}", index + 1),
    };
    Input {
        title,
        observation_id: observation_id.map(str::to_owned),
        seen,
    }
}

fn presence(seen: bool, observation_id: Option<&str>) -> Input {
    Input {
        title: "New item presence".into(),
        observation_id: observation_id.map(str::to_owned),
        seen,
    }
}

impl LearningTrace {
    pub(super) fn new(trace: Producer) -> Self {
        Self {
            trace,
            next_key: 0,
            patterns: BTreeMap::new(),
        }
    }

    pub(super) fn update(&mut self, history: &History) {
        let examples = history.patterns();
        self.patterns.retain(|pattern, detection| {
            if examples.contains_key(pattern) {
                return true;
            }
            detection.clear(&self.trace);
            false
        });
        for (pattern, examples) in examples {
            let title = pattern.title();
            let detection = self.patterns.entry(pattern).or_insert_with(|| {
                self.next_key += 1;
                Detection {
                    key: format!("learned:{}", self.next_key),
                    examples: Vec::new(),
                    published: None,
                }
            });
            if detection.examples == examples {
                continue;
            }
            let next = if examples.len() < 2 {
                "Observe another demonstration"
            } else {
                "Wait for a new item in this context"
            };
            let watch = Watch {
                key: detection.key.clone(),
                title: title.into(),
                source: Source::Learned,
                status: "pending".into(),
                inputs: (0..2)
                    .map(|index| {
                        let example = examples.get(index);
                        demonstration(
                            index,
                            example.is_some(),
                            example.and_then(|example| example.observation_id.as_deref()),
                        )
                    })
                    .chain([presence(false, None)])
                    .collect(),
                next: next.into(),
            };
            if detection.published.as_ref() != Some(&watch) {
                self.trace.watch(Emitter::Agent, watch.clone());
                detection.published = Some(watch);
            }
            detection.examples = examples;
        }
    }

    pub(super) fn matched(
        &self,
        learned: &Learned,
        observation_id: Option<&str>,
    ) -> Option<Attempt> {
        let detection = self.patterns.get(&learned.pattern())?;
        let attempt = self.trace.attempt_without_cause();
        attempt.emit(
            Emitter::Agent,
            Fact::Proposed {
                source: Source::Learned,
            },
            None,
        );
        attempt.emit(
            Emitter::Agent,
            Fact::Inputs {
                key: detection.key.clone(),
                inputs: learned
                    .observation_ids()
                    .enumerate()
                    .map(|(index, id)| demonstration(index, true, id))
                    .chain([presence(true, observation_id)])
                    .collect(),
            },
            None,
        );
        Some(attempt)
    }

    pub(super) fn clear(&mut self) {
        for (_, mut detection) in std::mem::take(&mut self.patterns) {
            detection.clear(&self.trace);
        }
    }
}

impl Drop for LearningTrace {
    fn drop(&mut self) {
        self.clear();
    }
}

impl Detection {
    fn clear(&mut self, trace: &Producer) {
        if self.published.take().is_some() {
            trace.clear_watch(Emitter::Agent, self.key.clone());
        }
    }
}
