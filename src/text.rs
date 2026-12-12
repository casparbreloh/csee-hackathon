use icu_normalizer::ComposingNormalizerBorrowed;
use icu_properties::{
    CodePointMapData, CodePointSetData,
    props::{DefaultIgnorableCodePoint, GeneralCategory, JoinControl, VariationSelector},
};

const NFC: ComposingNormalizerBorrowed<'static> = ComposingNormalizerBorrowed::new_nfc();

fn visible_char(c: char) -> bool {
    !CodePointSetData::new::<DefaultIgnorableCodePoint>().contains(c)
        && CodePointMapData::<GeneralCategory>::new().get(c) != GeneralCategory::Format
        && c != '\u{2800}'
        && (!c.is_control() || c.is_whitespace())
}

fn safe_text(text: &str) -> bool {
    text.chars().all(|c| {
        if c.is_control() {
            return matches!(c, '\r' | '\n' | '\t');
        }
        visible_char(c)
            || CodePointSetData::new::<JoinControl>().contains(c)
            || CodePointSetData::new::<VariationSelector>().contains(c)
    })
}

fn visible_chars(text: &str) -> impl Iterator<Item = char> {
    text.chars().filter(|&c| visible_char(c))
}

pub(crate) fn visible_key(text: &str) -> String {
    if text.bytes().all(|b| b.is_ascii_graphic()) {
        return text.to_owned();
    }
    NFC.normalize_iter(visible_chars(text))
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn visible(text: &str) -> bool {
    text.len() <= 4096 && safe_text(text) && visible_chars(text).any(|c| !c.is_whitespace())
}
