use super::{INVALID, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{env, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    time::timeout,
};

const SCRIPT: &str = include_str!("inline.js");
const DISCONNECTED: &str = "An existing, connected Agent Browser session is required";

pub(super) struct Browser<'a> {
    session: &'a str,
    pub origin: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Page {
    origin: String,
    pub candidate: Option<Candidate>,
    pub outcome: Option<Outcome>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Candidate {
    pub token: String,
    pub label: String,
    pub prefix: String,
}

impl Candidate {
    pub fn fresh_token(&self) -> bool {
        self.token.len() == 36
            && self.token.bytes().enumerate().all(|(i, c)| match i {
                8 | 13 | 18 | 23 => c == b'-',
                14 => c == b'4',
                _ => c.is_ascii_hexdigit(),
            })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Outcome {
    pub token: String,
    pub status: Status,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Status {
    Shown,
    Hidden,
    Verified,
    Dismissed,
    Stale,
    Failed,
}

fn trusted(origin: &str) -> bool {
    let Some((scheme, authority)) = origin.split_once("://") else {
        return false;
    };
    let host = authority
        .rsplit_once(':')
        .filter(|(_, port)| port.parse::<u16>().is_ok())
        .map_or(authority, |(host, _)| host);
    match scheme {
        "http" => matches!(host, "localhost" | "127.0.0.1" | "[::1]"),
        "https" => {
            !host.is_empty()
                && host.len() <= 255
                && (host
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-'))
                    || host
                        .strip_prefix('[')
                        .and_then(|s| s.strip_suffix(']'))
                        .is_some_and(|s| s.parse::<std::net::Ipv6Addr>().is_ok()))
        }
        _ => false,
    }
}

async fn command(session: &str, script: Option<&str>) -> Option<Value> {
    let args = if script.is_some() {
        ["eval", "--stdin"]
    } else {
        ["session", "list"]
    };
    let keys = [
        "PATH",
        "HOME",
        "USERPROFILE",
        "SYSTEMROOT",
        "LOCALAPPDATA",
        "TMP",
        "TEMP",
        "TMPDIR",
        "XDG_RUNTIME_DIR",
        "AGENT_BROWSER_SOCKET_DIR",
        "AGENT_BROWSER_EXECUTABLE_PATH",
    ];
    let mut child = Command::new("agent-browser")
        .args(["--json", "--session", session])
        .args(args)
        .env_clear()
        .envs(
            keys.into_iter()
                .filter_map(|key| Some((key, env::var_os(key)?))),
        )
        .env("AGENT_BROWSER_NO_VERSION_CHECK", "1")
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
    let mut output = Vec::new();
    child
        .stdout
        .take()?
        .take(128 * 1024)
        .read_to_end(&mut output)
        .await
        .ok()?;
    if !child.wait().await.ok()?.success() {
        return None;
    }
    let mut result: Value = serde_json::from_slice(&output).ok()?;
    (result["success"] == true).then(|| result["data"].take())
}

async fn evaluate(session: &str, request: Value) -> Result<Page> {
    let script = format!("({SCRIPT})({request})");
    let mut response = timeout(Duration::from_secs(3), async {
        let sessions = command(session, None).await?;
        if !sessions["sessions"]
            .as_array()?
            .iter()
            .any(|name| name == session)
        {
            return None;
        }
        command(session, Some(&script)).await
    })
    .await
    .ok()
    .flatten()
    .ok_or(DISCONNECTED)?;
    if response["lifecycle"]["reused"] != true {
        return Err(DISCONNECTED.into());
    }
    let page: Page = serde_json::from_value(response["result"].take()).map_err(|_| INVALID)?;
    let source = response["origin"].as_str().ok_or(INVALID)?;
    if !source
        .strip_prefix(&page.origin)
        .is_some_and(|path| path.is_empty() || path.starts_with('/'))
        || !request["origin"].is_null() && request["origin"] != page.origin
    {
        return Err(INVALID.into());
    }
    Ok(page)
}

impl<'a> Browser<'a> {
    pub async fn connect(session: &'a str) -> Result<Self> {
        let page = evaluate(session, json!({"op":"poll", "origin":null})).await?;
        if !trusted(&page.origin) || page.candidate.is_some() || page.outcome.is_some() {
            return Err(INVALID.into());
        }
        Ok(Self {
            session,
            origin: page.origin,
        })
    }

    pub async fn poll(&self) -> Result<Page> {
        evaluate(self.session, json!({"op":"poll", "origin":self.origin})).await
    }

    pub async fn show(&self, token: &str, suffix: &str) -> Result<bool> {
        let request = json!({"op":"show","origin":self.origin,"token":token,"suffix":suffix});
        let page = evaluate(self.session, request).await?;
        let outcome = page.outcome.ok_or(INVALID)?;
        if outcome.token != token || page.candidate.is_some() {
            return Err(INVALID.into());
        }
        match outcome.status {
            Status::Shown => Ok(true),
            Status::Hidden | Status::Stale => Ok(false),
            _ => Err(INVALID.into()),
        }
    }

    pub async fn clear(&self) -> Result<()> {
        let page = evaluate(self.session, json!({"op":"clear", "origin":self.origin})).await?;
        if page.candidate.is_some() || page.outcome.is_some() {
            return Err(INVALID.into());
        }
        Ok(())
    }
}
