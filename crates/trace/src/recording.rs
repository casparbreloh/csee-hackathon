use crate::{Event, Fact, Gap, Subscription};
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, OpenOptions},
    io::{self, BufRead, BufWriter, Write},
    path::Path,
    sync::mpsc::{self, RecvTimeoutError},
    thread::{self, JoinHandle},
    time::Duration,
};

const VERSION: u32 = 2;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "record", rename_all = "snake_case")]
pub enum Record {
    Header {
        version: u32,
        run_id: String,
        started_unix_us: u64,
    },
    Event {
        event: Event,
    },
    Complete {
        last_sequence: u64,
    },
}

pub struct Recorder {
    stop: mpsc::Sender<()>,
    writer: JoinHandle<io::Result<()>>,
}

impl Recorder {
    pub fn start(path: &Path, stream: Subscription) -> io::Result<Self> {
        let file = private_file(path)?;
        let (stop, signal) = mpsc::channel();
        let writer = thread::Builder::new()
            .name("carry-trace-writer".into())
            .spawn(move || write_recording(file, stream, signal))?;
        Ok(Self { stop, writer })
    }

    pub fn finish(self) -> io::Result<()> {
        let _ = self.stop.send(());
        self.abort()
    }

    pub fn abort(self) -> io::Result<()> {
        drop(self.stop);
        self.writer
            .join()
            .map_err(|_| io::Error::other("trace writer stopped"))?
    }
}

pub(crate) fn private_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

pub(crate) fn line(out: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    serde_json::to_writer(&mut *out, value)?;
    out.write_all(b"\n")
}

impl Subscription {
    pub fn header(&self) -> Record {
        Record::Header {
            version: VERSION,
            run_id: self.run_id().to_owned(),
            started_unix_us: self.producer.0.started_unix_us,
        }
    }
}

fn write_recording(
    file: File,
    mut stream: Subscription,
    signal: mpsc::Receiver<()>,
) -> io::Result<()> {
    let mut out = BufWriter::new(file);
    line(&mut out, &stream.header())?;
    let mut last_sequence = 0;
    loop {
        let state = signal.recv_timeout(Duration::from_millis(50));
        for event in stream.read() {
            last_sequence = event.sequence;
            line(&mut out, &Record::Event { event })?;
        }
        match state {
            Ok(()) => {
                out.flush()?;
                out.get_ref().sync_data()?;
                line(&mut out, &Record::Complete { last_sequence })?;
                out.flush()?;
                return out.get_ref().sync_data();
            }
            Err(RecvTimeoutError::Disconnected) => return out.flush(),
            Err(RecvTimeoutError::Timeout) => out.flush()?,
        }
    }
}

pub struct Recording {
    pub header: Record,
    pub events: Vec<Event>,
    pub complete: bool,
}

impl Recording {
    pub fn is_lossless(&self) -> bool {
        self.complete
            && !self
                .events
                .iter()
                .any(|event| matches!(event.fact, Fact::Gap { .. }))
    }

    pub fn read(mut input: impl BufRead) -> io::Result<Self> {
        let invalid =
            || io::Error::new(io::ErrorKind::InvalidData, "invalid Carry trace recording");
        let mut row = Vec::new();
        input.read_until(b'\n', &mut row)?;
        let header = serde_json::from_slice(&row)?;
        let Record::Header {
            version: VERSION,
            run_id,
            ..
        } = &header
        else {
            return Err(invalid());
        };
        let mut complete = false;
        let mut events = Vec::new();
        let mut sequence = 0_u64;
        loop {
            row.clear();
            if input.read_until(b'\n', &mut row)? == 0 {
                break;
            }
            if complete {
                return Err(invalid());
            }
            if !row.ends_with(b"\n") {
                break;
            }
            match serde_json::from_slice(&row)? {
                Record::Event { event } if &event.run_id == run_id => {
                    let advance = match event.fact {
                        Fact::Gap {
                            missed,
                            reason: Gap::Retention,
                        } if missed > 0 => missed,
                        _ => 1,
                    };
                    if sequence.checked_add(advance) != Some(event.sequence) {
                        return Err(invalid());
                    }
                    sequence = event.sequence;
                    events.push(event);
                }
                Record::Complete { last_sequence } if sequence == last_sequence => complete = true,
                _ => return Err(invalid()),
            }
        }
        Ok(Self {
            header,
            events,
            complete,
        })
    }
}
