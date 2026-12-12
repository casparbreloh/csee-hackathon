#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act<'a> {
    Press {
        role: &'a str,
        label: &'a str,
    },
    Type {
        role: &'a str,
        label: &'a str,
        secure: bool,
    },
    Keys {
        combo: &'a str,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Run<'a> {
    Background,
    Foreground { allowed: &'a [String] },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    Ask { question: String },
    Refuse { reason: String },
}

const VERBS: [&str; 33] = [
    "send",
    "submit",
    "delete",
    "pay",
    "buy",
    "purchase",
    "sign",
    "publish",
    "post",
    "transfer",
    "checkout",
    "erase",
    "unsubscribe",
    "confirm",
    "senden",
    "absenden",
    "abschicken",
    "verschicken",
    "versenden",
    "einreichen",
    "übermitteln",
    "löschen",
    "bezahlen",
    "zahlen",
    "kaufen",
    "bestellen",
    "unterschreiben",
    "unterzeichnen",
    "signieren",
    "veröffentlichen",
    "überweisen",
    "bestätigen",
    "entleeren",
];
const PHRASES: [&[&str]; 4] = [
    &["place", "order"],
    &["order", "now"],
    &["check", "out"],
    &["empty", "trash"],
];
const HARMLESS: [&[&str]; 4] = [
    &["sign", "in"],
    &["sign", "up"],
    &["sign", "out"],
    &["check", "out", "later"],
];
const SENDING: [&str; 7] = [
    "send",
    "senden",
    "absenden",
    "abschicken",
    "verschicken",
    "versenden",
    "submit",
];
const MAIL: [&str; 6] = [
    "mail",
    "outlook",
    "spark",
    "airmail",
    "thunderbird",
    "mimestream",
];
const CHAT: [&str; 7] = [
    "messages", "slack", "whatsapp", "teams", "telegram", "discord", "signal",
];
const UNLABELLED: &str = "Press this unlabelled control?";
const PRESSABLE: [&str; 8] = [
    "",
    "button",
    "menuitem",
    "menubaritem",
    "link",
    "menubutton",
    "popupbutton",
    "dockitem",
];

fn words(label: &str) -> Vec<String> {
    label
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn contains(words: &[String], phrase: &[&str]) -> bool {
    words
        .windows(phrase.len())
        .any(|run| run.iter().zip(phrase).all(|(word, wanted)| word == wanted))
}

fn irreversible(words: &[String]) -> bool {
    if HARMLESS.iter().any(|phrase| contains(words, phrase)) {
        return false;
    }
    words.iter().any(|word| VERBS.contains(&word.as_str()))
        || PHRASES.iter().any(|phrase| contains(words, phrase))
}

fn mail(app: &str) -> bool {
    let app = app.to_lowercase();
    MAIL.iter().any(|name| app.contains(name))
}

fn role(role: &str) -> String {
    let role = role.trim().to_lowercase();
    role.strip_prefix("ax").unwrap_or(&role).to_owned()
}

fn spoken(label: &str) -> String {
    label
        .trim()
        .trim_end_matches(['…', '.', '!', '?', ':', ' '])
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn chat(app: &str) -> bool {
    let app = app.to_lowercase();
    CHAT.iter().any(|name| app.contains(name))
}

fn press(app: &str, kind: &str, label: &str) -> Verdict {
    let said = words(label);
    if !PRESSABLE.contains(&role(kind).as_str()) {
        return Verdict::Allow;
    }
    if said.is_empty() {
        return Verdict::Ask {
            question: UNLABELLED.to_owned(),
        };
    }
    if !irreversible(&said) {
        return Verdict::Allow;
    }
    let sending = said.iter().any(|word| SENDING.contains(&word.as_str()));
    let question = if sending && mail(app) {
        "Send this email?".to_owned()
    } else if sending && chat(app) {
        "Send this message?".to_owned()
    } else {
        format!("{}?", spoken(label))
    };
    Verdict::Ask { question }
}

#[derive(Default)]
struct Combo {
    command: bool,
    shift: bool,
    option: bool,
    control: bool,
    key: String,
}

fn combo(text: &str) -> Combo {
    let mut combo = Combo::default();
    let mut rest = String::new();
    for c in text.chars() {
        match c {
            '⌘' => combo.command = true,
            '⇧' => combo.shift = true,
            '⌥' => combo.option = true,
            '⌃' => combo.control = true,
            '⏎' | '↩' => rest.push_str("+return"),
            '⌫' => rest.push_str("+delete"),
            other => rest.push(other),
        }
    }
    for part in rest.to_lowercase().split(['+', '-', ' ']) {
        match part {
            "" => {}
            "cmd" | "command" => combo.command = true,
            "shift" => combo.shift = true,
            "opt" | "option" | "alt" => combo.option = true,
            "ctrl" | "control" => combo.control = true,
            "enter" => "return".clone_into(&mut combo.key),
            "backspace" => "delete".clone_into(&mut combo.key),
            key => key.clone_into(&mut combo.key),
        }
    }
    combo
}

fn keys(app: &str, text: &str) -> Verdict {
    let combo = combo(text);
    let question = match (
        combo.command,
        combo.shift,
        combo.option,
        combo.control,
        combo.key.as_str(),
    ) {
        (true, false, false, false, "return") | (true, true, false, false, "d") if mail(app) => {
            "Send this email?"
        }
        (_, false, false, false, "return") if chat(app) => "Send this message?",
        (true, false, false, false, "delete") => "Move to Trash?",
        (true, false, true, false, "delete") => "Delete immediately?",
        (true, true, _, false, "delete") => "Empty the Trash?",
        _ => return Verdict::Allow,
    };
    Verdict::Ask {
        question: question.to_owned(),
    }
}

fn secure(kind: &str, flagged: bool) -> bool {
    flagged || role(kind).contains("secure")
}

pub fn check(app: &str, act: &Act<'_>, run: &Run<'_>) -> Verdict {
    if let Act::Type {
        role,
        secure: flagged,
        ..
    } = act
        && secure(role, *flagged)
    {
        return Verdict::Refuse {
            reason: "Carry never types into a secure field".to_owned(),
        };
    }
    if let Run::Foreground { allowed } = run
        && !allowed
            .iter()
            .any(|name| name.trim().eq_ignore_ascii_case(app.trim()))
    {
        return Verdict::Refuse {
            reason: format!("{} is not one of the apps Carry may use here", app.trim()),
        };
    }
    match act {
        Act::Press { role, label } => press(app, role, label),
        Act::Type { .. } => Verdict::Allow,
        Act::Keys { combo } => keys(app, combo),
    }
}
