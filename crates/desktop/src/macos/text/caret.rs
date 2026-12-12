use carry_agent::{Adapter, Change, complete::sensitive, text::fields};
use carry_desktop::marker::{INSET, Rect, SINGLE_LINE};
use std::error::Error;

#[derive(Clone, PartialEq)]
pub struct Metadata {
    pub role: String,
    pub subrole: Option<String>,
    pub label: String,
    pub hints: Vec<String>,
    pub unique: bool,
    pub editable: bool,
    pub multiline: bool,
    pub grid: bool,
    pub bounds: Rect,
    pub caret: Rect,
    pub location: isize,
    pub length: isize,
}

pub struct Typeface {
    pub name: String,
    pub points: f64,
    width: f64,
}

impl Typeface {
    pub fn new(name: &str, points: f64, width: f64) -> Option<Self> {
        (!name.trim().is_empty()
            && name.len() <= 128
            && !name.chars().any(char::is_control)
            && (5.0..=96.0).contains(&points)
            && (0.25..=128.).contains(&width))
        .then(|| Self {
            name: name.into(),
            points,
            width,
        })
    }

    pub fn size(&self, measured: f64, line: f64) -> Option<f64> {
        let scale = self.width / measured;
        if !(0.5..=3.0).contains(&scale) {
            return None;
        }
        let size = if (self.width - measured).abs() <= 0.6 {
            self.points
        } else {
            self.points * scale
        };
        ((6.0..=36.0).contains(&size) && (0.5..=1.15).contains(&(size / line))).then_some(size)
    }
}

fn plain(text: &str) -> bool {
    text.len() <= 4096
        && !text.chars().any(|c| c.is_control() || matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'))
        && text.chars().any(char::is_alphanumeric)
}

fn visible(rect: Rect) -> bool {
    rect.x.is_finite()
        && rect.y.is_finite()
        && rect.width.is_finite()
        && rect.height.is_finite()
        && (rect.x + rect.width).is_finite()
        && (rect.y + rect.height).is_finite()
        && rect.height > 0.
}

pub fn aligned(field: Rect, caret: Rect, offset: isize, previous: Option<Rect>) -> Option<Rect> {
    let fits = |line: Rect| {
        visible(line)
            && line.y >= field.y
            && line.y + line.height <= field.y + field.height
            && line.x >= field.x
            && line.x + line.width <= field.x + field.width
    };
    if !visible(caret) || offset < 0 || !(0.0..=4.0).contains(&caret.width) {
        return None;
    }
    let shifted = Rect {
        y: caret.y + caret.height,
        ..caret
    };
    if offset > 0
        && let Some(glyph) = previous
        && fits(glyph)
        && fits(shifted)
        && glyph.width > 0.
        && (glyph.x + glyph.width - caret.x).abs() <= 1.
        && (glyph.y - shifted.y).abs() <= 1.
        && (glyph.height - caret.height).abs() <= 1.
    {
        return Some(Rect {
            y: glyph.y,
            ..caret
        });
    }
    if fits(caret) {
        return Some(caret);
    }
    (offset == 0
        && fits(shifted)
        && (shifted.y + shifted.height / 2. - field.y - field.height / 2.).abs() <= 2.)
        .then_some(shifted)
}

pub fn insertion(
    field: Rect,
    native: Option<Rect>,
    measured: Option<Rect>,
    offset: isize,
) -> Option<Rect> {
    let Some(line) = measured else {
        return aligned(field, native?, offset, None);
    };
    if offset == 0
        && let Some(raw) = native
    {
        return aligned(field, raw, offset, None);
    }
    let position = Rect { width: 0., ..line };
    if !visible(line)
        || line.width < 0.
        || line.width > 4.
        || position.x < field.x
        || position.x > field.x + field.width
        || position.y < field.y
        || position.y + position.height > field.y + field.height
    {
        return None;
    }
    if let Some(raw) = native
        && visible(raw)
        && ((raw.x - line.x).abs() > 2. || (raw.y - line.y).abs() > line.height + 1.)
    {
        return None;
    }
    Some(position)
}

pub fn editor_label<'a>(
    document: bool,
    title: Option<&'a str>,
    description: Option<Option<&'a str>>,
    identified: bool,
) -> Option<&'a str> {
    if description.is_none() && !(document && identified) {
        return None;
    }
    [title, description.flatten()]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|s| !s.is_empty())
        .or_else(|| document.then_some("Document text"))
}

pub fn can_insert(
    role: &str,
    enabled: Option<bool>,
    settable: bool,
    focused: bool,
    marked: isize,
) -> bool {
    settable && focused && marked == 0 && enabled.unwrap_or(role == "AXTextArea")
}

pub fn paragraph_end(location: isize, count: i64, following: Option<&str>) -> bool {
    let at = location as i64;
    at >= 0
        && (at == count
            || (at < count && matches!(following, Some("\r" | "\n" | "\u{2028}" | "\u{2029}"))))
}

impl Metadata {
    pub fn sample_len(&self) -> Option<usize> {
        let count = usize::try_from(self.location).ok()?;
        Some(if self.multiline {
            count.min(1024)
        } else {
            count
        })
    }

    fn eligible(&self) -> bool {
        let field = self.bounds;
        let caret = self.caret;
        matches!(
            (self.role.as_str(), self.multiline, self.subrole.as_deref()),
            ("AXTextField", false, None | Some("AXStandardTextField")) | ("AXTextArea", true, None)
        ) && self.unique
            && self.editable
            && !self.grid
            && self.location >= 0
            && self.length == 0
            && plain(&self.label)
            && !sensitive(&self.label)
            && !self.hints.iter().any(|hint| sensitive(hint))
            && visible(field)
            && field.width > 0.
            && visible(caret)
            && (0.0..=4.0).contains(&caret.width)
            && caret.height < SINGLE_LINE
            && caret.x >= field.x
            && caret.x + caret.width <= field.x + field.width
            && caret.y >= field.y
            && caret.y + caret.height <= field.y + field.height
    }
}

pub trait Editor: Clone + PartialEq {
    type Lease;
    fn acquire(&self) -> Option<Self::Lease>;
    fn focused(&self) -> bool;
    fn metadata(&self) -> Option<Metadata>;
    fn value(&self, expected: &Metadata) -> Option<String>;
    fn insert(
        &self,
        lease: &Self::Lease,
        suffix: &str,
        current: &mut dyn FnMut() -> bool,
    ) -> Result<bool, Box<dyn Error>>;
}

#[derive(Clone, PartialEq)]
pub struct Snapshot<E> {
    app: String,
    pub(super) editor: E,
    info: Metadata,
    text: String,
    start: usize,
    utf16: usize,
}

impl<E: Editor> Snapshot<E> {
    pub fn capture(app: &str, editor: E) -> Option<Self> {
        let snapshot = Self::inspect(app, editor)?;
        (snapshot.ghost().width > 2. * INSET).then_some(snapshot)
    }

    fn inspect(app: &str, editor: E) -> Option<Self> {
        if app.trim().is_empty() || !editor.focused() {
            return None;
        }
        let info = editor.metadata()?;
        if !info.eligible() || !editor.focused() {
            return None;
        }
        let text = editor.value(&info)?;
        let start = if info.multiline {
            text.rmatch_indices(['\n', '\r', '\u{2028}', '\u{2029}'])
                .next()
                .map_or(0, |(i, end)| i + end.len())
        } else {
            0
        };
        let prefix = &text[start..];
        let utf16 = usize::try_from(info.location).ok()?;
        if (!prefix.is_empty() && !plain(prefix))
            || sensitive(prefix)
            || text.encode_utf16().count() != info.sample_len()?
            || (utf16 > info.sample_len()? && start == 0)
            || !editor.focused()
        {
            return None;
        }
        Some(Self {
            app: app.into(),
            editor,
            info,
            text,
            start,
            utf16,
        })
    }

    pub fn same_field(&self, other: &Self) -> bool {
        self.app == other.app
            && self.editor == other.editor
            && self.info.label == other.info.label
            && self.info.hints == other.info.hints
    }

    pub fn label(&self) -> &str {
        &self.info.label
    }

    pub fn prefix(&self) -> &str {
        &self.text[self.start..]
    }

    pub fn utf16(&self) -> usize {
        self.utf16
    }

    pub fn bounds(&self) -> Rect {
        self.info.bounds
    }

    pub fn caret(&self) -> Rect {
        self.info.caret
    }

    pub fn ghost(&self) -> Rect {
        let caret = self.caret();
        let x = caret.x + caret.width - INSET;
        Rect {
            x,
            width: self.bounds().x + self.bounds().width - x,
            ..caret
        }
    }

    pub fn current(&self) -> bool {
        Self::capture(&self.app, self.editor.clone()).as_ref() == Some(self)
    }

    pub fn adapter(&self, change: &Change) -> Option<Append<E>> {
        let [field] = fields(change) else { return None };
        let suffix = field.value.strip_prefix(self.prefix())?;
        if self.prefix().is_empty()
            || change.app != self.app
            || field.label != self.label()
            || field.before.as_deref() != Some(self.prefix())
            || (self.info.multiline
                && suffix.encode_utf16().count() > carry_agent::complete::MAX_SUFFIX_UNITS)
            || suffix.trim().is_empty()
            || !plain(&field.value)
            || sensitive(&field.value)
            || sensitive(suffix)
        {
            return None;
        }
        Some(Append {
            shown: self.clone(),
            change: change.clone(),
            ready: false,
            lease: None,
            current: Box::new(|| true),
        })
    }
}

pub struct Append<E: Editor> {
    lease: Option<E::Lease>,
    shown: Snapshot<E>,
    change: Change,
    ready: bool,
    current: Box<dyn Fn() -> bool>,
}

impl<E: Editor> Append<E> {
    pub fn guard(&mut self, current: impl Fn() -> bool + 'static) {
        self.current = Box::new(current);
    }
}

impl<E: Editor> Adapter for Append<E> {
    type Error = Box<dyn Error>;

    fn current(&mut self, change: &Change) -> Result<bool, Self::Error> {
        self.lease = None;
        self.ready = false;
        if change != &self.change || !(self.current)() {
            return Ok(false);
        }
        self.lease = self.shown.editor.acquire();
        self.ready = self.lease.is_some() && self.shown.current();
        Ok(self.ready)
    }

    fn apply(&mut self, change: &Change) -> Result<bool, Self::Error> {
        self.apply_if(change, &mut || true)
    }

    fn apply_if(
        &mut self,
        change: &Change,
        current: &mut dyn FnMut() -> bool,
    ) -> Result<bool, Self::Error> {
        if !std::mem::take(&mut self.ready)
            || change != &self.change
            || !current()
            || !(self.current)()
        {
            return Ok(false);
        }
        let suffix = &fields(change)[0].value[self.shown.prefix().len()..];
        let editor = &self.shown.editor;
        let Some(lease) = &self.lease else {
            return Ok(false);
        };
        editor.insert(lease, suffix, &mut || {
            self.shown.current()
                && current()
                && editor.focused()
                && editor.value(&self.shown.info).as_deref() == Some(self.shown.text.as_str())
                && editor.focused()
                && (self.current)()
        })
    }

    fn holds(&mut self, change: &Change) -> Result<bool, Self::Error> {
        if change != &self.change {
            return Ok(false);
        }
        Ok(
            Snapshot::inspect(&self.shown.app, self.shown.editor.clone()).is_some_and(|after| {
                after.same_field(&self.shown)
                    && after.prefix() == fields(change)[0].value
                    && after.utf16
                        == self.shown.utf16
                            + fields(change)[0].value[self.shown.prefix().len()..]
                                .encode_utf16()
                                .count()
            }),
        )
    }
}
