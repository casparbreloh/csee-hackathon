use std::{io, sync::Mutex, time::Duration};

use tokio::sync::broadcast;

use crate::{
    event_workflow::{DecisionMode, SignalFrame, Workflow},
    live_source::{Watch, WatchConfig},
    request_profiles::RequestProfiles,
};

pub(super) use crate::live_source::WorkflowProgress as Progress;

pub(super) struct WorkflowFeed {
    snapshot: Mutex<Option<Progress>>,
    updates: broadcast::Sender<Progress>,
}

impl Default for WorkflowFeed {
    fn default() -> Self {
        Self {
            snapshot: Mutex::default(),
            updates: broadcast::channel(32).0,
        }
    }
}

impl WorkflowFeed {
    pub(super) fn subscribe(&self) -> (Option<Progress>, broadcast::Receiver<Progress>) {
        let snapshot = self.snapshot.lock().expect("workflow progress lock");
        (snapshot.clone(), self.updates.subscribe())
    }

    pub(super) async fn run(
        &self,
        workflow: Workflow,
        decisions: DecisionMode,
        frames: impl IntoIterator<Item = SignalFrame>,
        interval: Duration,
    ) -> io::Result<()> {
        let mut watch = Watch::new(
            WatchConfig::new(RequestProfiles::default()).with_decisions(workflow, decisions),
        );
        {
            let mut snapshot = self.snapshot.lock().expect("workflow progress lock");
            if snapshot.is_some() {
                return Err(io::Error::other(
                    "the Inspector already has a workflow replay",
                ));
            }
            let current = watch.progress().remove(0);
            *snapshot = Some(current.clone());
            let _ = self.updates.send(current);
        }
        for frame in frames {
            if !interval.is_zero() {
                tokio::time::sleep(interval).await;
            }
            watch
                .ingest_with_progress(&frame, |progress| self.publish(progress))
                .await?;
        }
        watch.finish(|progress| self.publish(progress));
        Ok(())
    }

    fn publish(&self, current: &Progress) {
        let mut snapshot = self.snapshot.lock().expect("workflow progress lock");
        *snapshot = Some(current.clone());
        let _ = self.updates.send(current.clone());
    }
}
