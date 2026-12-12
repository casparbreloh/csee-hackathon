use std::{
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub const BUNDLED: &str = include_str!("../../profiles/purchase.v1.json");

pub struct InspectorStartup {
    directory: tempfile::TempDir,
}

impl InspectorStartup {
    pub fn missing_profile() -> Self {
        Self {
            directory: tempfile::tempdir().unwrap(),
        }
    }

    pub fn with_profile(json: &str) -> Self {
        let startup = Self::missing_profile();
        std::fs::write(startup.directory.path().join("profiles.json"), json).unwrap();
        startup
    }

    #[track_caller]
    pub fn should_reject_profile(&self, reason: &str) {
        self.should_fail_with(&["profiles.json", reason]);
    }

    #[track_caller]
    pub fn should_fail_before_capture(&self, reason: &str) {
        self.should_fail_with(&[reason]);
    }

    #[track_caller]
    pub fn should_reject_signal_replay_without_workflow(&self) {
        self.should_fail_with_args(
            &["--signals", "trace.ndjson"],
            &["--signals requires --workflow"],
        );
    }

    #[track_caller]
    fn should_fail_with(&self, messages: &[&str]) {
        self.should_fail_with_args(&["--profiles", "profiles.json"], messages);
    }

    #[track_caller]
    fn should_fail_with_args(&self, args: &[&str], messages: &[&str]) {
        let mut inspector = Command::new(env!("CARGO_BIN_EXE_observation-inspector"))
            .current_dir(self.directory.path())
            .args(args)
            .args(["--assets", "missing-assets"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let start = Instant::now();
        while inspector.try_wait().unwrap().is_none() {
            if start.elapsed() >= Duration::from_secs(5) {
                let _ = inspector.kill();
                let _ = inspector.wait();
                panic!("inspector failed to exit before the startup deadline");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let output = inspector.wait_with_output().unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty(), "inspector announced startup");
        let stderr = String::from_utf8_lossy(&output.stderr);
        for message in messages {
            assert!(stderr.contains(message), "expected {message:?}: {stderr}");
        }
    }
}
