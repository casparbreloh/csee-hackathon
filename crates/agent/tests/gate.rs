use carry_agent::gate::{Act, Run, Verdict, check};

const BACKGROUND: Run<'static> = Run::Background;

fn press<'a>(role: &'a str, label: &'a str) -> Act<'a> {
    Act::Press { role, label }
}

fn ask(question: &str) -> Verdict {
    Verdict::Ask {
        question: question.into(),
    }
}

#[test]
fn irreversible_buttons_ask_in_english_and_german() {
    let table = [
        ("Mail", "AXButton", "Send", "Send this email?"),
        ("Requests", "AXButton", "Send", "Send?"),
        ("Requests", "AXButton", "Submit request…", "Submit request?"),
        (
            "Finder",
            "AXMenuItem",
            "Delete Immediately...",
            "Delete Immediately?",
        ),
        ("Shop", "AXButton", "Pay now", "Pay now?"),
        ("Shop", "AXButton", "Buy", "Buy?"),
        ("Shop", "AXLink", "Purchase", "Purchase?"),
        ("Shop", "AXButton", "Place order", "Place order?"),
        ("Shop", "AXButton", "Confirm order", "Confirm order?"),
        ("Preview", "AXButton", "Sign", "Sign?"),
        ("Pages", "AXButton", "Publish", "Publish?"),
        ("Bank", "AXButton", "Transfer", "Transfer?"),
        ("Shop", "button", "Check out", "Check out?"),
        ("Mail", "AXButton", "Senden", "Send this email?"),
        ("Formular", "AXButton", "Absenden", "Absenden?"),
        (
            "Formular",
            "AXButton",
            "Antrag einreichen",
            "Antrag einreichen?",
        ),
        (
            "Finder",
            "AXMenuItem",
            "Sofort löschen …",
            "Sofort löschen?",
        ),
        ("Shop", "AXButton", "Jetzt kaufen", "Jetzt kaufen?"),
        (
            "Shop",
            "AXButton",
            "Zahlungspflichtig bestellen",
            "Zahlungspflichtig bestellen?",
        ),
        ("Bank", "AXButton", "Bezahlen", "Bezahlen?"),
        ("Bank", "AXButton", "Überweisen", "Überweisen?"),
        ("Vertrag", "AXButton", "Unterschreiben", "Unterschreiben?"),
        ("Blog", "AXButton", "Veröffentlichen", "Veröffentlichen?"),
        (
            "Shop",
            "AXButton",
            "Bestellung bestätigen",
            "Bestellung bestätigen?",
        ),
        ("Requests", "", "Send", "Send?"),
    ];
    for (app, role, label, question) in table {
        assert_eq!(
            check(app, &press(role, label), &BACKGROUND),
            ask(question),
            "{app} · {role} · {label}"
        );
    }
}

#[test]
fn ordinary_and_lookalike_buttons_are_allowed() {
    let table = [
        ("Mail", "AXButton", "Save"),
        ("Mail", "AXButton", "Cancel"),
        ("Mail", "AXButton", "Sending options"),
        ("Shop", "AXButton", "Sign in"),
        ("Shop", "AXButton", "Sign up"),
        ("Shop", "AXButton", "Sign out"),
        ("Shop", "AXButton", "Order history"),
        ("Requests", "AXButton", "OK"),
        ("Requests", "AXButton", "Speichern"),
        ("Requests", "AXButton", "Abbrechen"),
        ("Shop", "AXButton", "Anmelden"),
        ("Requests", "AXTextField", "Send to"),
        ("Requests", "AXStaticText", "Delete"),
        ("Requests", "AXCell", "Pay"),
    ];
    for (app, role, label) in table {
        assert_eq!(
            check(app, &press(role, label), &BACKGROUND),
            Verdict::Allow,
            "{app} · {role} · {label}"
        );
    }
}

#[test]
fn a_pressable_without_a_readable_label_asks_because_its_effect_is_unknown() {
    for (role, label) in [
        ("AXButton", ""),
        ("AXButton", "   "),
        ("AXButton", "\u{100170}"),
        ("AXButton", "↑"),
        ("", ""),
        ("AXMenuItem", "…"),
    ] {
        assert_eq!(
            check("Requests", &press(role, label), &BACKGROUND),
            ask("Press this unlabelled control?"),
            "{role} · {label:?}"
        );
    }
    for role in ["AXTextField", "AXScrollArea", "AXCell", "AXStaticText"] {
        assert_eq!(
            check("Numbers", &press(role, ""), &BACKGROUND),
            Verdict::Allow,
            "{role} has no effect of its own"
        );
    }
}

#[test]
fn return_in_a_chat_app_sends_and_asks() {
    for app in ["Messages", "Slack", "WhatsApp", "Microsoft Teams"] {
        assert_eq!(
            check(app, &Act::Keys { combo: "return" }, &BACKGROUND),
            ask("Send this message?"),
            "{app}"
        );
    }
    assert_eq!(
        check(
            "Messages",
            &Act::Keys {
                combo: "shift+return"
            },
            &BACKGROUND
        ),
        Verdict::Allow,
        "shift+return is a new line"
    );
    assert_eq!(
        check("Slack", &press("AXButton", "Send now"), &BACKGROUND),
        ask("Send this message?")
    );
}

#[test]
fn key_combos_that_send_or_delete_ask() {
    let table = [
        ("Mail", "cmd+return", Some("Send this email?")),
        ("Microsoft Outlook", "⌘⏎", Some("Send this email?")),
        ("Mail", "shift+cmd+d", Some("Send this email?")),
        ("Finder", "cmd+delete", Some("Move to Trash?")),
        ("Finder", "⌥⌘⌫", Some("Delete immediately?")),
        ("Finder", "shift+cmd+delete", Some("Empty the Trash?")),
        ("Numbers", "cmd+return", None),
        ("Mail", "return", None),
        ("Mail", "cmd+s", None),
        ("TextEdit", "shift+cmd+d", None),
    ];
    for (app, combo, question) in table {
        assert_eq!(
            check(app, &Act::Keys { combo }, &BACKGROUND),
            question.map_or(Verdict::Allow, ask),
            "{app} · {combo}"
        );
    }
}

#[test]
fn secure_fields_are_refused_and_plain_typing_is_allowed() {
    let refused = [
        Act::Type {
            role: "AXSecureTextField",
            label: "Password",
            secure: false,
        },
        Act::Type {
            role: "AXTextField",
            label: "PIN",
            secure: true,
        },
    ];
    for act in refused {
        assert!(
            matches!(check("Bank", &act, &BACKGROUND), Verdict::Refuse { .. }),
            "{act:?}"
        );
    }
    assert_eq!(
        check(
            "Requests",
            &Act::Type {
                role: "AXTextField",
                label: "Send to",
                secure: false
            },
            &BACKGROUND
        ),
        Verdict::Allow,
        "typing is never irreversible on its own"
    );
}

#[test]
fn foreground_runs_stay_inside_the_allowed_apps() {
    let allowed = ["Numbers".to_owned(), "Finder".to_owned()];
    let foreground = Run::Foreground { allowed: &allowed };
    assert_eq!(
        check("numbers", &press("AXButton", "Save"), &foreground),
        Verdict::Allow
    );
    assert_eq!(
        check(
            "Finder",
            &Act::Keys {
                combo: "cmd+delete"
            },
            &foreground
        ),
        ask("Move to Trash?"),
        "an allowed app still asks before an irreversible step"
    );
    let Verdict::Refuse { reason } = check("Mail", &press("AXButton", "Save"), &foreground) else {
        panic!("Mail is not allowed");
    };
    assert!(reason.contains("Mail"), "{reason}");
    assert!(matches!(
        check("Terminal", &Act::Keys { combo: "return" }, &foreground),
        Verdict::Refuse { .. }
    ));
    assert!(
        matches!(
            check(
                "Numbers",
                &Act::Type {
                    role: "AXSecureTextField",
                    label: "Password",
                    secure: true
                },
                &foreground
            ),
            Verdict::Refuse { .. }
        ),
        "secure fields are refused in allowed apps too"
    );
}
