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

fn visible_key(text: &str) -> String {
    if text.bytes().all(|b| b.is_ascii_graphic()) {
        return text.to_owned();
    }
    NFC.normalize_iter(visible_chars(text))
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn identifier(s: &str) -> bool {
    visible(s) && !s.chars().any(char::is_control)
}

pub(crate) fn label_key(label: &str) -> String {
    visible_key(label)
        .trim_end_matches(':')
        .trim()
        .to_lowercase()
}

pub(crate) fn visible(text: &str) -> bool {
    text.len() <= 4096 && safe_text(text) && visible_chars(text).any(|c| !c.is_whitespace())
}

pub(crate) const SENSITIVE_PARTS: &[&str] = &[
    "password",
    "passcode",
    "passkey",
    "passphrase",
    "secret",
    "token",
    "payment",
    "creditcard",
    "cardnumber",
    "securitycode",
    "verificationcode",
    "onetime",
    "apikey",
    "pincode",
    "userpin",
    "cardcvv",
    "cardcvc",
];
pub(crate) const SENSITIVE_WORDS: &[&str] = &["pin", "otp", "totp", "cvv", "cvc", "ssn", "iban"];

pub(crate) fn sensitive(label: &str) -> bool {
    let label = visible_key(label);
    let mut chars = label.chars().peekable();
    let mut previous = ' ';
    let mut words = String::new();
    while let Some(c) = chars.next() {
        if c.is_ascii_uppercase()
            && (previous.is_ascii_lowercase()
                || previous.is_ascii_uppercase()
                    && chars.peek().is_some_and(char::is_ascii_lowercase))
        {
            words.push(' ');
        }
        words.push(c.to_ascii_lowercase());
        previous = c;
    }
    let compact: String = words.chars().filter(char::is_ascii_alphanumeric).collect();
    SENSITIVE_PARTS.iter().any(|term| compact.contains(term))
        || words
            .split(|c: char| !c.is_ascii_alphabetic())
            .any(|word| SENSITIVE_WORDS.contains(&word))
}
