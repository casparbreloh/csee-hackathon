use super::Result;
use carry_agent::live::DecisionCheckpoint;
use carry_observation::{
    capture::Observation,
    inspector::{Inspector, TraceFeed, default_assets},
};
use carry_trace::{
    Collector,
    recording::Recorder,
    replay_inputs::{InputRecorder, InputSink},
};
use serde::Serialize;
use std::{
    env,
    net::{Ipv4Addr, TcpListener},
    path::{Path, PathBuf},
};
use tokio::runtime::{Builder, Runtime};

pub(super) struct TraceHost {
    _collector: Collector,
    recorder: Option<Recorder>,
    replay: Option<InputRecorder<Input>>,
    inspector: Option<Runtime>,
    observations: Option<Inspector>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum Input {
    Decision {
        checkpoint: Box<DecisionCheckpoint>,
    },
    Observation {
        event: Box<Observation>,
    },
    Desk {
        at_ms: u64,
        stage: &'static str,
        app: String,
        read: Read,
    },
}

#[derive(Serialize)]
#[serde(tag = "read", rename_all = "snake_case")]
pub(super) enum Read {
    Frontmost {
        result: bool,
    },
    Table {
        name: String,
        rows: Option<Vec<Vec<String>>>,
    },
    Fields {
        slots: Option<Vec<Field>>,
    },
    Folder {
        name: String,
        entries: Option<Vec<String>>,
    },
}

#[derive(Serialize)]
pub(super) struct Field {
    pub(super) label: String,
    pub(super) value: Option<String>,
    pub(super) secure: bool,
}

impl TraceHost {
    pub(super) fn open(collector: Collector) -> Result<(Self, Option<InputSink<Input>>)> {
        let listener = match env::var("CARRY_TRACE_INSPECTOR_PORT") {
            Ok(port) => Some(TcpListener::bind((
                Ipv4Addr::LOCALHOST,
                port.parse::<u16>()?,
            ))?),
            Err(env::VarError::NotPresent) => None,
            Err(error) => return Err(error.into()),
        };
        let replay_path = env::var_os("CARRY_REPLAY_INPUTS");
        let trace_path = env::var_os("CARRY_TRACE_RECORDING");
        if replay_path.is_some() && trace_path.is_none() {
            return Err("CARRY_REPLAY_INPUTS requires CARRY_TRACE_RECORDING".into());
        }
        let recorder = trace_path
            .map(|path| Recorder::start(Path::new(&path), collector.subscribe()))
            .transpose()?;
        let (replay, inputs) = if let Some(path) = replay_path {
            let (writer, sink) =
                InputRecorder::start(Path::new(&path), collector.subscribe().run_id(), 128)?;
            (Some(writer), Some(sink))
        } else {
            (None, None)
        };
        let (inspector, observations) = if let Some(listener) = listener {
            let address = listener.local_addr()?;
            let assets = env::var_os("CARRY_TRACE_INSPECTOR_ASSETS")
                .map_or_else(default_assets, PathBuf::from);
            let observations = Inspector::new();
            let router = TraceFeed::Live {
                trace: collector.subscribe(),
                inspector: observations.clone(),
            }
            .router(address, assets);
            println!("Carry Inspector stream: http://{address}/api/carry-trace");
            println!("Carry Inspector: http://{address}/");
            listener.set_nonblocking(true)?;
            let runtime = Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()?;
            runtime.spawn(async move {
                let result = async {
                    let listener = tokio::net::TcpListener::from_std(listener)?;
                    axum::serve(listener, router).await
                }
                .await;
                if let Err(error) = result {
                    eprintln!("Carry Inspector stopped: {error}");
                }
            });
            (Some(runtime), Some(observations))
        } else {
            (None, None)
        };
        Ok((
            Self {
                _collector: collector,
                recorder,
                replay,
                inspector,
                observations,
            },
            inputs,
        ))
    }

    pub(super) fn observations(&self) -> Option<&Inspector> {
        self.observations.as_ref()
    }

    pub(super) fn finish(&mut self, healthy: bool) -> Result<()> {
        self.stop_inspector();
        let trace = self.recorder.take().map_or(Ok(()), |writer| {
            if healthy {
                writer.finish()
            } else {
                writer.abort()
            }
        });
        let inputs = self.replay.take().map_or(Ok(()), |writer| {
            if healthy {
                writer.finish()
            } else {
                writer.abort()
            }
        });
        match (trace, inputs) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(error), Ok(())) => Err(format!("Carry trace writer: {error}").into()),
            (Ok(()), Err(error)) => Err(format!("Replay input writer: {error}").into()),
            (Err(trace), Err(inputs)) => {
                Err(format!("Carry trace writer: {trace}; replay input writer: {inputs}").into())
            }
        }
    }
}

impl TraceHost {
    fn stop_inspector(&mut self) {
        if let Some(runtime) = self.inspector.take() {
            runtime.shutdown_background();
        }
    }
}

impl Drop for TraceHost {
    fn drop(&mut self) {
        self.stop_inspector();
    }
}
