use carry_agent::text::{Form, Slot};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{error::Error, path::PathBuf, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const FAILED: &str = "Could not verify the selected Agent Browser session";
const SCRIPT: &str = include_str!("browser.js");

#[derive(Clone)]
pub struct Browser {
    program: PathBuf,
    session: String,
}

#[derive(Deserialize)]
struct Identity {
    origin: String,
    title: String,
    label: String,
    key: String,
}

pub struct BrowserField {
    browser: Browser,
    identity: Identity,
}

impl Browser {
    pub fn new(program: impl Into<PathBuf>, session: &str) -> Result<Self> {
        if session.is_empty()
            || session == "default"
            || session.starts_with('-')
            || session.len() > 64
            || !session
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        {
            return Err("Choose a dedicated browser session by name".into());
        }
        Ok(Self {
            program: program.into(),
            session: session.into(),
        })
    }

    async fn command(&self, script: Option<&str>) -> Option<Value> {
        let arguments = if script.is_some() {
            ["eval", "--stdin"]
        } else {
            ["session", "list"]
        };
        let mut child = Command::new(&self.program)
            .args(["--json", "--session", &self.session])
            .args(arguments)
            .env_remove("OPENAI_API_KEY")
            .env_remove("OPENAI_BASE_URL")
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

    fn evaluate(&self, input: Value) -> Result<Value> {
        let script = format!("{SCRIPT}({input})");
        std::thread::scope(|scope| {
            scope
                .spawn(move || {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .ok()?;
                    runtime.block_on(async {
                        tokio::time::timeout(Duration::from_secs(4), async {
                            if input["action"] == "list" {
                                let active = self.command(None).await?;
                                if !active["sessions"]
                                    .as_array()?
                                    .iter()
                                    .any(|name| name == &self.session)
                                {
                                    return None;
                                }
                            }
                            let mut data = self.command(Some(&script)).await?;
                            (data["lifecycle"]["reused"] == true).then(|| data["result"].take())
                        })
                        .await
                        .ok()
                        .flatten()
                    })
                })
                .join()
                .ok()
                .flatten()
                .ok_or_else(|| FAILED.into())
        })
    }

    pub fn fields(&self) -> Result<Vec<BrowserField>> {
        let list = self.evaluate(json!({"action":"list"}))?;
        let fields: Vec<Identity> = serde_json::from_value(list).map_err(|_| FAILED)?;
        Ok(fields
            .into_iter()
            .map(|identity| BrowserField {
                browser: self.clone(),
                identity,
            })
            .collect())
    }
}

impl BrowserField {
    pub fn origin(&self) -> &str {
        &self.identity.origin
    }
    pub fn title(&self) -> &str {
        &self.identity.title
    }
    pub fn label(&self) -> &str {
        &self.identity.label
    }
}

impl Form for BrowserField {
    type Error = Box<dyn Error>;

    fn slots(&mut self) -> Result<Vec<Slot>> {
        let value = self
            .browser
            .evaluate(json!({"action":"read", "key":self.identity.key}))?;
        Ok(vec![Slot {
            label: self.identity.label.clone(),
            value: value.as_str().ok_or(FAILED)?.to_owned(),
            secure: false,
        }])
    }

    fn write(&mut self, label: &str, value: &str) -> Result<()> {
        if label == self.label()
            && self.browser.evaluate(json!({
                "action":"write", "key":self.identity.key, "text":value,
            }))? == true
        {
            Ok(())
        } else {
            Err(FAILED.into())
        }
    }
}
