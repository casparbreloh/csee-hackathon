use std::{
    io::{self, BufRead, BufReader, Read},
    process::{Child, ChildStdout},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use crate::{
    capture::domain::NativeEvent, changes::ChangeConfig, request_profiles::RequestProfiles,
};

const MAX_EVENT_BYTES: u64 = 1024 * 1024;

#[derive(Clone, Debug, Default)]
pub struct CaptureOptions {
    pub request_permission: bool,
    pub duration: Option<Duration>,
    pub permission_check_only: bool,
    pub purchase_selections: bool,
    pub mail_numbers: bool,
    pub request_profiles: RequestProfiles,
    pub changes: Option<ChangeConfig>,
}

pub(crate) struct MacosSource {
    child: Arc<Mutex<Child>>,
    stdout: BufReader<ChildStdout>,
    stopping: Arc<AtomicBool>,
    ended: bool,
}

impl MacosSource {
    #[cfg(target_os = "macos")]
    pub fn start(options: CaptureOptions) -> io::Result<Self> {
        use std::process::{Command, Stdio};

        if options.duration.is_some_and(|duration| duration.is_zero()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "capture duration must be positive",
            ));
        }
        let mut command = Command::new(env!("CARRY_MACOS_CAPTURE_HELPER"));
        if options.request_permission {
            command.arg("--request-permission");
        }
        if options.permission_check_only {
            command.arg("--check-permission");
        }
        if options.purchase_selections {
            command.arg("--purchase-selections");
        }
        if options.mail_numbers {
            command.arg("--mail-numbers");
        }
        if (options.purchase_selections || options.mail_numbers) && !options.permission_check_only {
            command
                .arg("--request-profiles")
                .arg(options.request_profiles.native_json());
        }
        if let Some(changes) = options
            .changes
            .as_ref()
            .filter(|_| !options.permission_check_only)
        {
            command.arg("--changes").arg(changes.native_json());
        }
        if let Some(duration) = options.duration {
            command.args(["--duration-seconds", &duration.as_secs_f64().to_string()]);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let stdout = BufReader::new(child.stdout.take().expect("piped native stdout"));
        Ok(Self {
            child: Arc::new(Mutex::new(child)),
            stdout,
            stopping: Arc::default(),
            ended: false,
        })
    }

    #[cfg(not(target_os = "macos"))]
    pub fn start(_options: CaptureOptions) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "live capture requires macOS",
        ))
    }

    pub(crate) fn stopper(&self) -> CaptureStop {
        CaptureStop {
            child: self.child.clone(),
            stopping: self.stopping.clone(),
        }
    }

    fn child(&self) -> MutexGuard<'_, Child> {
        self.child
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn read_event(&mut self) -> io::Result<Option<NativeEvent>> {
        let mut line = Vec::new();
        let read = Read::by_ref(&mut self.stdout)
            .take(MAX_EVENT_BYTES + 1)
            .read_until(b'\n', &mut line)?;
        if read == 0 {
            self.ended = true;
            let status = self.child().wait()?;
            return if status.success() || (self.stopping.load(Ordering::Acquire) && killed(status))
            {
                Ok(None)
            } else {
                Err(io::Error::other(format!(
                    "native observation source exited: {status}"
                )))
            };
        }
        if !line.ends_with(b"\n") && line.len() as u64 <= MAX_EVENT_BYTES {
            let status = self.child().wait()?;
            if self.stopping.load(Ordering::Acquire) && killed(status) {
                self.ended = true;
                return Ok(None);
            }
        }
        decode_event(&line).map(Some)
    }
}

impl Iterator for MacosSource {
    type Item = io::Result<NativeEvent>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.ended {
            return None;
        }
        match self.read_event() {
            Ok(Some(event)) => Some(Ok(event)),
            Ok(None) => None,
            Err(error) => {
                self.ended = true;
                let mut child = self.child();
                let _ = child.kill();
                let _ = child.wait();
                Some(Err(error))
            }
        }
    }
}

impl Drop for MacosSource {
    fn drop(&mut self) {
        let mut child = self.child();
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[cfg(unix)]
fn killed(status: std::process::ExitStatus) -> bool {
    use std::os::unix::process::ExitStatusExt;
    status.signal() == Some(9)
}

#[cfg(not(unix))]
fn killed(_: std::process::ExitStatus) -> bool {
    false
}

#[derive(Clone)]
pub(crate) struct CaptureStop {
    child: Arc<Mutex<Child>>,
    stopping: Arc<AtomicBool>,
}

impl CaptureStop {
    pub(crate) fn stop(&self) {
        let mut child = self
            .child
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if matches!(child.try_wait(), Ok(None)) && child.kill().is_ok() {
            self.stopping.store(true, Ordering::Release);
        }
    }
}

fn decode_event(line: &[u8]) -> io::Result<NativeEvent> {
    if line.len() as u64 > MAX_EVENT_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "native event exceeds 1 MiB",
        ));
    }
    if !line.ends_with(b"\n") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "incomplete native event",
        ));
    }
    serde_json::from_slice(line).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn scripted_source(script: &str) -> MacosSource {
        use std::process::{Command, Stdio};
        let mut child = Command::new("sh")
            .args(["-c", script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        MacosSource {
            child: Arc::new(Mutex::new(child)),
            stdout,
            stopping: Arc::default(),
            ended: false,
        }
    }

    #[test]
    #[cfg(unix)]
    fn clean_source_exit_finishes_the_stream() {
        let mut source = scripted_source("exit 0");
        assert!(source.next().is_none());
        assert!(source.child().try_wait().unwrap().unwrap().success());
    }

    #[test]
    #[cfg(unix)]
    fn failing_source_exit_is_reported_once_and_reaped() {
        let mut source = scripted_source("exit 7");
        let error = source.next().unwrap().unwrap_err();
        assert!(error.to_string().contains("7"));
        assert!(source.next().is_none());
        assert!(source.child().try_wait().unwrap().is_some());
    }

    #[test]
    #[cfg(unix)]
    fn malformed_source_is_stopped_and_reaped() {
        let mut source = scripted_source("printf 'invalid\\n'; exec sleep 30");
        assert_eq!(
            source.next().unwrap().unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert!(source.next().is_none());
        assert!(source.child().try_wait().unwrap().is_some());
    }

    #[test]
    fn native_permission_payload_is_parsed() {
        let event = decode_event(
            b"{\"kind\":\"accessibility_permission\",\"observed_at_ms\":42,\"granted\":false}\n",
        )
        .unwrap();
        assert_eq!(event.observed_at_ms, 42);
        assert_eq!(
            event.change,
            crate::capture::Change::AccessibilityPermission { granted: false }
        );
    }

    #[test]
    fn malformed_unknown_and_incomplete_events_are_explicit_errors() {
        for line in [
            b"not json\n".as_slice(),
            b"{\"kind\":\"unknown\",\"observed_at_ms\":1}\n",
            b"{}",
        ] {
            assert_eq!(
                decode_event(line).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
    }

    #[test]
    fn oversized_events_are_rejected_without_parsing() {
        let line = vec![b' '; MAX_EVENT_BYTES as usize + 1];
        assert_eq!(
            decode_event(&line).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
}
