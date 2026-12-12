use carry_desktop::browser::Browser;

#[test]
fn the_browser_needs_an_explicit_named_session() {
    for name in [
        "",
        "default",
        "--auto-connect",
        "../demo",
        "two sessions",
        "x\ny",
    ] {
        assert!(Browser::new("agent-browser", name).is_err());
    }
    assert!(Browser::new("agent-browser", "test_notes-2").is_ok());
}

#[cfg(unix)]
mod session {
    use super::*;
    use carry_agent::{OfferExit, Trace, text::Form};
    use std::{fs, os::unix::fs::PermissionsExt};

    fn scripted(directory: &std::path::Path, session: &str) -> Browser {
        let path = directory.join("agent-browser");
        fs::write(
            &path,
            r#"#!/usr/bin/env python3
import sys, json, pathlib
root = pathlib.Path(__file__).parent
options = sys.argv[1:]
assert options[:3] == ["--json", "--session", options[2]]
if options[3:] == ["session","list"]:
    data = {"sessions":["fictional"]}
else:
    assert options[2:] == ["fictional","eval","--stdin"]
    source = sys.stdin.read()
    request = json.loads(source.splitlines()[-1][1:-1])
    action = request["action"]
    with (root / "log").open("a") as log:
        print(action, file=log)
    slot = root / "reply"
    if action == "list":
        result = [{"origin":"https://desk.invalid","title":"Ticket","key":"f1","label":"Reply"}]
    elif action == "write":
        assert request["key"] == "f1"
        assert not slot.exists()
        slot.write_text(request["text"])
        result = True
    else:
        assert action == "read" and request["key"] == "f1"
        result = slot.read_text() if slot.exists() else ""
    data = {"result":result, "lifecycle":{"reused":True}}
print(json.dumps({"success":True,"data":data}))
"#,
        )
        .unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        Browser::new(path, session).unwrap()
    }

    #[tokio::test]
    async fn a_draft_passes_only_the_approved_literal_on_stdin_and_reads_it_back() {
        let dir = tempfile::tempdir().unwrap();
        let browser = scripted(dir.path(), "fictional");
        let text = "R&D's \"proof\"\n${line} `print` 🖨";
        for accept in [false, true] {
            let field = browser.fields().unwrap().remove(0);
            let origin = field.origin().to_owned();
            let label = field.label().to_owned();
            assert_eq!(field.title(), "Ticket");
            let (result, trace) = Trace::draft(field, &origin, &label, text, None).await;
            let draft = result.unwrap().unwrap();
            assert!(!trace.model_called());
            assert!(!dir.path().join("reply").exists());
            if accept {
                assert!(draft.accept().receipt().verified);
            } else {
                draft.end(OfferExit::Dismissed);
            }
        }
        assert_eq!(fs::read_to_string(dir.path().join("reply")).unwrap(), text);
        let log = fs::read_to_string(dir.path().join("log")).unwrap();
        assert_eq!(log.lines().filter(|s| *s == "write").count(), 1);
        assert!(log.ends_with("write\nread\n"));
    }

    #[test]
    fn unavailable_sessions_and_other_fields_never_receive_an_eval_or_write() {
        let dir = tempfile::tempdir().unwrap();
        assert!(scripted(dir.path(), "absent").fields().is_err());
        assert!(!dir.path().join("log").exists());
        let mut field = scripted(dir.path(), "fictional")
            .fields()
            .unwrap()
            .remove(0);
        assert!(field.write("Another field", "test").is_err());
        assert_eq!(
            fs::read_to_string(dir.path().join("log")).unwrap(),
            "list\n"
        );
    }
}
