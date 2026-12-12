use crate::recording::{line, private_file};
use serde::Serialize;
use std::{
    io::{self, BufWriter, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc::{self, SyncSender, TrySendError},
    },
    thread::{self, JoinHandle},
};

enum Message<T> {
    Input(T),
    Stop { complete: bool },
}

pub struct InputSink<T> {
    queue: SyncSender<Message<T>>,
    missed: Arc<AtomicU64>,
}

impl<T> Clone for InputSink<T> {
    fn clone(&self) -> Self {
        Self {
            queue: self.queue.clone(),
            missed: self.missed.clone(),
        }
    }
}

impl<T> InputSink<T> {
    pub fn record(&self, input: T) {
        if let Err(TrySendError::Full(_)) = self.queue.try_send(Message::Input(input)) {
            self.missed.fetch_add(1, Relaxed);
        }
    }
}

pub struct InputRecorder<T> {
    queue: SyncSender<Message<T>>,
    writer: JoinHandle<io::Result<()>>,
}

#[derive(Serialize)]
#[serde(tag = "record", rename_all = "snake_case")]
enum Record<'a, T> {
    Header { version: u32, run_id: &'a str },
    Input { input: T },
    Complete { missed: u64 },
}

impl<T: Serialize + Send + 'static> InputRecorder<T> {
    pub fn start(path: &Path, run_id: &str, capacity: usize) -> io::Result<(Self, InputSink<T>)> {
        let file = private_file(path)?;
        let run_id = run_id.to_owned();
        let (queue, events) = mpsc::sync_channel(capacity);
        let missed = Arc::new(AtomicU64::new(0));
        let dropped = missed.clone();
        let writer = thread::Builder::new()
            .name("carry-input-writer".into())
            .spawn(move || {
                let mut out = BufWriter::new(file);
                line(
                    &mut out,
                    &Record::<T>::Header {
                        version: 1,
                        run_id: &run_id,
                    },
                )?;
                out.flush()?;
                while let Ok(event) = events.recv() {
                    match event {
                        Message::Input(input) => {
                            line(&mut out, &Record::Input { input })?;
                            out.flush()?;
                        }
                        Message::Stop { complete } => {
                            if complete {
                                line(
                                    &mut out,
                                    &Record::<T>::Complete {
                                        missed: dropped.load(Relaxed),
                                    },
                                )?;
                            }
                            break;
                        }
                    }
                }
                out.flush()?;
                out.get_ref().sync_data()
            })?;
        let sink = InputSink {
            queue: queue.clone(),
            missed,
        };
        Ok((Self { queue, writer }, sink))
    }

    pub fn finish(self) -> io::Result<()> {
        self.stop(true)
    }

    pub fn abort(self) -> io::Result<()> {
        self.stop(false)
    }

    fn stop(self, complete: bool) -> io::Result<()> {
        let _ = self.queue.send(Message::Stop { complete });
        self.writer
            .join()
            .map_err(|_| io::Error::other("replay input writer stopped"))?
    }
}
