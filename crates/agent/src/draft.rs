use crate::{
    Adapter, Approval, Change, DecisionError, Executed, Field, OfferExit, OpenAI, Target, Usage,
    decision::{complete, visible},
    text::{Form, Text, TextError},
    trace::Resolution,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const INSTRUCTIONS: &str = "Draft text for one empty field from the user's request. Return just the requested content in text. Use null if you need more information, the request involves another action, or you cannot safely answer. Never claim to have sent, submitted or changed anything.";

#[derive(Serialize)]
struct Prompt<'a> {
    request: &'a str,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Reply {
    #[serde(deserialize_with = "Option::deserialize")]
    text: Option<String>,
}

pub struct Draft<S> {
    pub(crate) feedback: Resolution,
    target: Text<S>,
    change: Change,
}

fn acceptable(value: &str) -> bool {
    value.len() <= 4096 && visible(value)
}

impl<S: Form> Draft<S> {
    pub(crate) async fn prepare(
        form: S,
        app: &str,
        label: &str,
        request: &str,
        model: Option<(&OpenAI, &str)>,
        usage: &mut Option<Usage>,
    ) -> Result<Option<Self>, DecisionError> {
        if !acceptable(request) || !visible(app) || !visible(label) {
            return Ok(None);
        }
        let mut target = Text::new(form);
        let mut change = Change {
            app: app.into(),
            summary: format!("Fill {label}"),
            target: Target::Text {
                fields: vec![Field {
                    label: label.into(),
                    value: request.into(),
                    before: Some(String::new()),
                    guessed: model.is_some(),
                }],
            },
        };
        if !matches!(target.current(&change), Ok(true)) {
            return Ok(None);
        }
        if let Some((client, name)) = model {
            let Reply { text } =
                complete(client, name, &Prompt { request }, 0, INSTRUCTIONS, usage).await?;
            let Some(value) = text.filter(|s| acceptable(s)) else {
                return Ok(None);
            };
            if let Target::Text { fields } = &mut change.target {
                fields[0].value = value;
            }
        }
        Ok(Some(Self {
            feedback: Resolution::default(),
            target,
            change,
        }))
    }

    pub(crate) fn current(&mut self) -> bool {
        matches!(self.target.current(&self.change), Ok(true))
    }

    pub fn change(&self) -> &Change {
        &self.change
    }

    pub fn accept(mut self) -> Executed<TextError<S::Error>> {
        let changes = std::slice::from_ref(&self.change);
        let applied = Approval {
            feedback: self.feedback,
            changes,
        }
        .accept_changes(&mut [(&self.change, &mut self.target)]);
        Executed {
            changes: vec![self.change],
            applied,
        }
    }

    pub fn end(self, exit: OfferExit) {
        Approval {
            changes: std::slice::from_ref(&self.change),
            feedback: self.feedback,
        }
        .end(exit);
    }
}
