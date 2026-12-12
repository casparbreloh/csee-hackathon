use base64::{Engine, engine::general_purpose::STANDARD};
use carry_agent::{
    Matcher,
    live::{Coordinator, Desk, Situation},
    request::{Focus, Request},
    text::Slot,
};
use carry_desktop::sight::{Camera, Front, Glance, HINT, Sight};
use rig_core::providers::openai::OpenAIConfig;
use rig_http::test_utils::RecordingHttpClient;
use serde_json::json;

const SESSION: &str = "sight-session-1";
const ANSWER: &str = "The Kites sheet shows four orders, two still without a queue.";
const WINDOW: &[u8] = &[
    0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x42, 0x17,
];

struct Office;

impl Desk for Office {
    type Error = String;

    fn frontmost(&mut self, app: &str) -> bool {
        app == "Numbers"
    }

    fn table(&mut self, _: &str, _: &str) -> Result<Vec<Vec<String>>, String> {
        Ok([["Order", "Queue"], ["K-212", ""]]
            .iter()
            .map(|row| row.iter().map(|cell| (*cell).to_owned()).collect())
            .collect())
    }

    fn fields(&mut self, _: &str) -> Result<Vec<Slot>, String> {
        Ok(Vec::new())
    }

    fn folder(&mut self, _: &str, folder: &str) -> Result<Vec<String>, String> {
        Err(folder.to_owned())
    }
}

struct Lens {
    permitted: bool,
    bundle: &'static str,
    secure: bool,
    looks: usize,
    shots: usize,
}

fn lens() -> Lens {
    Lens {
        permitted: true,
        bundle: "com.apple.Numbers",
        secure: false,
        looks: 0,
        shots: 0,
    }
}

impl Camera for Lens {
    fn permitted(&mut self) -> bool {
        self.looks += 1;
        self.permitted
    }

    fn front(&mut self) -> Option<Front> {
        Some(Front {
            bundle: Some(self.bundle.to_owned()),
            secure: self.secure,
            own: false,
        })
    }

    fn capture(&mut self) -> Option<Vec<u8>> {
        self.shots += 1;
        Some(WINDOW.to_vec())
    }
}

fn model(answer: serde_json::Value) -> (RecordingHttpClient, carry_agent::OpenAI) {
    let answer = answer.to_string();
    let http = RecordingHttpClient::new(
        json!({
            "id": "resp_sight", "model": "test-model", "status": "completed",
            "output": [{"type":"message", "id":"msg_sight", "role":"assistant", "status":"completed",
                "content":[{"type":"output_text","text":answer,"annotations":[]}]}],
            "usage": {"input_tokens": 80, "output_tokens": 20, "total_tokens": 100}
        })
        .to_string(),
    );
    let client = OpenAIConfig::new("test").connect(http.clone());
    (http, client)
}

fn images(http: &RecordingHttpClient) -> Vec<usize> {
    let encoded = STANDARD.encode(WINDOW);
    http.requests()
        .iter()
        .map(|request| {
            String::from_utf8(request.body.to_vec())
                .unwrap()
                .matches(&encoded)
                .count()
        })
        .collect()
}

fn sent(http: &RecordingHttpClient) -> String {
    String::from_utf8(http.requests()[0].body.to_vec()).unwrap()
}

async fn ask(
    sight: &mut Sight,
    camera: &mut Lens,
    text: &str,
    at_ms: u64,
) -> (Glance, Option<String>, RecordingHttpClient) {
    let glance = sight.glance(text, true, camera);
    let mut coordinator = Coordinator::new(Vec::new());
    coordinator.situate(Situation {
        model: "test-model".into(),
        screen: glance.screen.clone(),
        ..Situation::default()
    });
    coordinator.see(glance.image.clone(), glance.hint);
    let (http, client) = model(json!({ "steps": [{"tool": "answer", "text": ANSWER}] }));
    let matcher = Matcher::Description {
        client: &client,
        model: "test-model",
        identity: &[],
    };
    assert!(coordinator.question(text, SESSION, at_ms));
    let ready = coordinator.due(&mut Office, at_ms).unwrap();
    let decided = Coordinator::decide(ready, Some(matcher)).await;
    assert!(
        coordinator
            .settle(decided, &mut Office, |_| at_ms)
            .is_none()
    );
    (glance, coordinator.reply(), http)
}

#[tokio::test]
async fn a_free_text_question_sends_the_front_window_once_in_the_one_answer_call() {
    let mut sight = Sight::new(None);
    let mut camera = lens();
    let (glance, reply, http) = ask(&mut sight, &mut camera, "what's in this window", 1_000).await;
    assert_eq!(camera.shots, 1);
    assert_eq!(glance.screen, "front window shared with each question");
    assert_eq!(reply.as_deref(), Some(ANSWER));
    assert_eq!(images(&http), vec![1], "one call carrying one image");
    let body = sent(&http);
    assert!(body.contains("screenshot of the user's front window"));
    assert!(body.contains("screen: front window shared with each question"));
}

#[tokio::test]
async fn a_clear_command_never_captures_and_its_call_carries_no_image() {
    let mut sight = Sight::new(None);
    let mut camera = lens();
    let text = "set Queue to Vendor review";
    let glance = sight.glance(text, true, &mut camera);
    assert_eq!((camera.looks, camera.shots), (0, 0));
    assert!(glance.image.is_none());
    let mut coordinator = Coordinator::new(Vec::new());
    coordinator.see(glance.image, glance.hint);
    let (http, client) = model(json!({"steps": [{"tool": "answer", "text": ANSWER}]}));
    let matcher = Matcher::Description {
        client: &client,
        model: "test-model",
        identity: &[],
    };
    assert!(coordinator.request(Request {
        transcript: text.into(),
        focus: Focus::Table {
            app: "Numbers".into(),
            table: "Kite orders".into(),
            columns: vec!["Order".into(), "Queue".into()],
            rows: vec!["K-212".into()],
            column: Some("Queue".into()),
        },
        session_id: SESSION.into(),
        at_ms: 1_000,
    }));
    let ready = coordinator.due(&mut Office, 1_000).unwrap();
    let _ = Coordinator::decide(ready, Some(matcher)).await;
    assert_eq!(
        images(&http),
        Vec::<usize>::new(),
        "the grammar fast path makes no call at all"
    );
}

#[tokio::test]
async fn a_focused_password_field_keeps_the_window_out_of_the_question() {
    let mut sight = Sight::new(None);
    let mut camera = Lens {
        secure: true,
        ..lens()
    };
    let (glance, reply, http) =
        ask(&mut sight, &mut camera, "what does this form need", 1_000).await;
    assert_eq!(camera.shots, 0);
    assert_eq!(glance.screen, "off, a password field is focused");
    assert_eq!(reply.as_deref(), Some(ANSWER));
    assert_eq!(images(&http), vec![0]);
    assert!(sent(&http).contains("screen: off, a password field is focused"));
}

#[tokio::test]
async fn a_denied_front_app_keeps_the_window_out_of_the_question() {
    let mut sight = Sight::new(None);
    let mut camera = Lens {
        bundle: "com.1password.1password",
        ..lens()
    };
    let (glance, _, http) = ask(&mut sight, &mut camera, "which login is this", 1_000).await;
    assert_eq!(camera.shots, 0);
    assert_eq!(glance.screen, "off, the front app is private");
    assert_eq!(images(&http), vec![0]);
}

#[tokio::test]
async fn the_setting_at_zero_turns_sight_off_without_touching_the_camera() {
    let mut sight = Sight::new(Some("0"));
    let mut camera = lens();
    let (glance, reply, http) = ask(&mut sight, &mut camera, "what's in this window", 1_000).await;
    assert_eq!((camera.looks, camera.shots), (0, 0));
    assert_eq!(glance.screen, "off, CARRY_CHAT_SCREEN=0");
    assert_eq!(reply.as_deref(), Some(ANSWER));
    assert_eq!(images(&http), vec![0]);
}

#[tokio::test]
async fn missing_screen_recording_answers_from_text_and_hints_only_once() {
    let mut sight = Sight::new(None);
    let mut camera = Lens {
        permitted: false,
        ..lens()
    };
    let (first, reply, http) = ask(&mut sight, &mut camera, "what's in this window", 1_000).await;
    assert_eq!(first.screen, "off, Screen Recording permission is missing");
    assert_eq!(reply, Some(format!("{ANSWER} {HINT}")));
    assert_eq!(images(&http), vec![0]);
    let (second, reply, http) = ask(&mut sight, &mut camera, "and now?", 2_000).await;
    assert!(second.hint.is_none());
    assert_eq!(reply.as_deref(), Some(ANSWER));
    assert_eq!(images(&http), vec![0]);
    assert_eq!(camera.shots, 0);
}
