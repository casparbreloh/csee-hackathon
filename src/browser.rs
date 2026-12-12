use crate::{Change, Key, Observation, Surface, text};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{io, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};

const HINT: &str = include_str!("hint.js");
const SCRIPT: &str = include_str!("browser.js");

pub struct Browser {
    session: String,
    origin: Option<String>,
    focused: Option<String>,
    approval: Option<(String, String)>,
    item: Option<String>,
    facts: Vec<String>,
    demonstrated: Vec<String>,
    committed: Option<Observation>,
}

#[derive(Deserialize)]
struct Snapshot {
    focused: Option<String>,
    origin: String,
    observation: Observation,
    demonstrated: Vec<String>,
    committed: Option<Observation>,
}

impl Browser {
    pub fn new(session: &str, item: Option<String>, facts: Vec<String>) -> io::Result<Self> {
        if session.is_empty()
            || session == "default"
            || session.starts_with('-')
            || session.len() > 64
            || !session
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            || (item.is_none() && !facts.is_empty())
            || facts
                .iter()
                .any(|label| Some(label) == item.as_ref() || label.trim().is_empty())
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(Self {
            session: session.into(),
            item,
            facts,
            origin: None,
            focused: None,
            approval: None,
            committed: None,
            demonstrated: Vec::new(),
        })
    }
    async fn command(&self, script: Option<&str>) -> Option<Value> {
        let arguments = if script.is_some() {
            ["eval", "--stdin"]
        } else {
            ["session", "list"]
        };
        let mut child = Command::new("agent-browser")
            .args(["--json", "--session", &self.session])
            .args(arguments)
            .env_remove("OPENAI_API_KEY")
            .env_remove("OPENAI_BASE_URL")
            .env_remove("LANGFUSE_PUBLIC_KEY")
            .env_remove("LANGFUSE_SECRET_KEY")
            .env_remove("LANGFUSE_PROJECT_ID")
            .env_remove("AGENT_BROWSER_AUTO_CONNECT")
            .env_remove("AGENT_BROWSER_CDP")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .ok()?;
        if let Some(script) = script {
            child
                .stdin
                .take()?
                .write_all(script.as_bytes())
                .await
                .ok()?;
        }
        let mut bytes = Vec::new();
        child
            .stdout
            .take()?
            .take(128 * 1024)
            .read_to_end(&mut bytes)
            .await
            .ok()?;
        if !child.wait().await.ok()?.success() {
            return None;
        }
        let mut response: Value = serde_json::from_slice(&bytes).ok()?;
        (response["success"] == true).then(|| response["data"].take())
    }

    async fn query(&self, input: Value) -> Option<Value> {
        if self.origin.is_none() {
            let active = self.command(None).await?;
            if !active["sessions"]
                .as_array()?
                .iter()
                .any(|name| name == &self.session)
            {
                return None;
            }
        }
        let hint = if input["suggest"].is_array() {
            HINT
        } else {
            "null"
        };
        let script = format!("{SCRIPT}({input}, {hint})");
        let mut data = self.command(Some(&script)).await?;
        (data["lifecycle"]["reused"] == true).then(|| data["result"].take())
    }

    pub fn wait_for_change(&mut self) {
        if self.evaluate(json!({"wait":true,"timeout":2200})).is_err() {
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    pub fn hint(&mut self, before: &Observation, changes: &[Change], timeout: Duration) -> Key {
        let request = json!({"before":before,"suggest":changes,
            "timeout":timeout.as_millis()});
        let key = self
            .evaluate(request)
            .ok()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or(Key::Hidden);
        self.approval = if let (Key::Tab(n), [first, ..]) = (&key, changes)
            && *n == changes.len()
        {
            Some((first.field.clone(), changes[n - 1].field.clone()))
        } else {
            None
        };
        key
    }

    fn evaluate(&self, mut input: Value) -> io::Result<Value> {
        input["origin"] = json!(self.origin);
        input["focus"] = json!(self.approval.as_ref().map(|(anchor, _)| anchor));
        input["item"] = json!(self.item);
        input["facts"] = json!(self.facts);
        input["sensitive"] = json!({"parts":text::SENSITIVE_PARTS, "words":text::SENSITIVE_WORDS});
        let timeout = Duration::from_millis(input["timeout"].as_u64().unwrap_or(0) + 4000);
        let run = || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .ok()?;
            runtime.block_on(async {
                tokio::time::timeout(timeout, self.query(input))
                    .await
                    .ok()?
            })
        };
        std::thread::scope(|scope| scope.spawn(run).join())
            .ok()
            .flatten()
            .ok_or_else(|| io::ErrorKind::NotConnected.into())
    }
}

impl Surface for Browser {
    fn focused(&self) -> Option<&str> {
        self.focused.as_deref()
    }

    fn can_present(&self, changes: &[Change]) -> bool {
        changes
            .iter()
            .any(|change| Some(change.field.as_str()) == self.focused())
    }
    fn read(&mut self) -> io::Result<Observation> {
        let snapshot: Snapshot =
            serde_json::from_value(self.evaluate(json!({}))?).map_err(|_| {
                self.approval = None;
                io::ErrorKind::NotFound
            })?;
        self.focused = snapshot.focused;
        self.committed = snapshot.committed;
        self.origin = Some(snapshot.origin);
        self.demonstrated = snapshot.demonstrated;
        Ok(snapshot.observation)
    }

    fn committed(&self) -> Option<&Observation> {
        self.committed.as_ref()
    }

    fn demonstrated(&self, field: &str) -> bool {
        self.demonstrated.iter().any(|s| s == field)
    }

    fn write(&mut self, approved: crate::Approved<'_>) -> io::Result<()> {
        let before = approved.before();
        let expires = (std::time::SystemTime::now() + approved.remaining())
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_millis();
        let change = approved.authorize()?;
        let written = self.origin.is_some()
            && self.evaluate(json!({"before":before,"edit":change,"expires":expires}))? == true;
        if !written
            || self
                .approval
                .as_ref()
                .is_some_and(|(_, last)| last == &change.field)
        {
            self.approval = None;
        }
        if written {
            Ok(())
        } else {
            Err(io::ErrorKind::InvalidData.into())
        }
    }
}
