use crate::{Adapter, Change, Field, Target};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Slot {
    pub label: String,
    pub value: String,
    pub secure: bool,
}

pub trait Form {
    type Error;
    fn slots(&mut self) -> Result<Vec<Slot>, Self::Error>;
    fn write(&mut self, label: &str, value: &str) -> Result<(), Self::Error>;
}

#[derive(Debug, Eq, PartialEq, thiserror::Error)]
pub enum TextError<E> {
    #[error("the text adapter only fills text fields")]
    NotText,
    #[error("no text field is labelled {0}")]
    Unmatched(String),
    #[error("more than one text field is labelled {0}")]
    Ambiguous(String),
    #[error("{0} is a secure field and is never written")]
    Secure(String),
    #[error("The offer changed after some fields were filled. Check the form.")]
    Interrupted,
    #[error("{0}")]
    Form(E),
}

pub fn same_label(label: &str, wanted: &str) -> bool {
    label_key(label) == label_key(wanted)
}

pub fn label_key(label: &str) -> String {
    label.trim().trim_end_matches(':').trim().to_lowercase()
}

pub fn same_text(read: &str, expected: &str) -> bool {
    let flat = |text: &str| text.replace("\r\n", "\n").replace('\r', "\n");
    flat(read) == flat(expected)
}

pub fn fields(change: &Change) -> &[Field] {
    match &change.target {
        Target::Text { fields } => fields,
        _ => &[],
    }
}

fn expected(field: &Field) -> &str {
    field.before.as_deref().unwrap_or("")
}

pub struct Text<S> {
    form: S,
}

impl<S: Form> Text<S> {
    pub fn new(form: S) -> Self {
        Self { form }
    }

    pub fn form(&mut self) -> &mut S {
        &mut self.form
    }

    fn matched<'c>(
        &mut self,
        change: &'c Change,
    ) -> Result<Vec<(Slot, &'c Field)>, TextError<S::Error>> {
        let Target::Text { fields } = &change.target else {
            return Err(TextError::NotText);
        };
        let slots = self.form.slots().map_err(TextError::Form)?;
        fields
            .iter()
            .enumerate()
            .map(|(index, field)| {
                let mut found = slots
                    .iter()
                    .filter(|slot| same_label(&slot.label, &field.label));
                let slot = found
                    .next()
                    .ok_or_else(|| TextError::Unmatched(field.label.clone()))?;
                let repeated = fields[..index]
                    .iter()
                    .any(|earlier| same_label(&earlier.label, &field.label));
                if found.next().is_some() || repeated {
                    return Err(TextError::Ambiguous(field.label.clone()));
                }
                if slot.secure {
                    return Err(TextError::Secure(field.label.clone()));
                }
                Ok((slot.clone(), field))
            })
            .collect()
    }
}

fn unchanged(matched: &[(Slot, &Field)]) -> bool {
    matched
        .iter()
        .all(|(slot, field)| same_text(&slot.value, expected(field)))
}

impl<S: Form> Adapter for Text<S> {
    type Error = TextError<S::Error>;

    fn current(&mut self, change: &Change) -> Result<bool, Self::Error> {
        Ok(unchanged(&self.matched(change)?))
    }

    fn apply(&mut self, change: &Change) -> Result<bool, Self::Error> {
        self.apply_if(change, &mut || true)
    }

    fn apply_if(
        &mut self,
        change: &Change,
        current: &mut dyn FnMut() -> bool,
    ) -> Result<bool, Self::Error> {
        let matched = self.matched(change)?;
        if !unchanged(&matched) {
            return Ok(false);
        }
        for (index, (slot, field)) in matched.into_iter().enumerate() {
            if !current() {
                return if index == 0 {
                    Ok(false)
                } else {
                    Err(TextError::Interrupted)
                };
            }
            self.form
                .write(&slot.label, &field.value)
                .map_err(TextError::Form)?;
        }
        Ok(true)
    }

    fn holds(&mut self, change: &Change) -> Result<bool, Self::Error> {
        Ok(self
            .matched(change)?
            .iter()
            .all(|(slot, field)| same_text(&slot.value, &field.value)))
    }
}
