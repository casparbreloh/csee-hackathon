use super::{GUEST_ROOT, SHARE, invalid};
use serde::Deserialize;
use std::{
    fs::{self, File},
    io::{self, ErrorKind, Write},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const STALE: Duration = Duration::from_secs(30 * 60);
const POLL: Duration = Duration::from_millis(500);
const BOOT: Duration = Duration::from_secs(180);
const SSH: [&str; 12] = [
    "-o",
    "StrictHostKeyChecking=no",
    "-o",
    "UserKnownHostsFile=/dev/null",
    "-o",
    "LogLevel=ERROR",
    "-o",
    "ConnectTimeout=5",
    "-o",
    "BatchMode=yes",
    "-o",
    "ServerAliveInterval=15",
];

pub trait Run {
    fn output(&mut self, program: &str, args: &[String]) -> io::Result<Output>;
    fn feed(&mut self, program: &str, args: &[String], input: &[u8]) -> io::Result<Output>;
    fn detach(&mut self, program: &str, args: &[String], log: &Path) -> io::Result<()>;
}

pub struct System;

impl Run for System {
    fn output(&mut self, program: &str, args: &[String]) -> io::Result<Output> {
        Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .output()
    }

    fn feed(&mut self, program: &str, args: &[String], input: &[u8]) -> io::Result<Output> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(input)?;
        }
        child.wait_with_output()
    }

    fn detach(&mut self, program: &str, args: &[String], log: &Path) -> io::Result<()> {
        let log = File::create(log)?;
        Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .process_group(0)
            .spawn()
            .map(drop)
    }
}

pub struct Lock {
    path: PathBuf,
    line: String,
}

fn age(path: &Path) -> Option<Duration> {
    let stamp = fs::metadata(path.join("owner"))
        .or_else(|_| fs::metadata(path))
        .and_then(|meta| meta.modified())
        .ok()?;
    SystemTime::now().duration_since(stamp).ok()
}

fn holder(path: &Path) -> String {
    fs::read_to_string(path.join("owner"))
        .ok()
        .and_then(|text| text.lines().next().map(str::to_owned))
        .unwrap_or_else(|| "someone".into())
}

impl Lock {
    pub fn acquire(path: &Path, who: &str, wait: Duration) -> io::Result<Self> {
        let start = Instant::now();
        let mut noted = false;
        loop {
            match fs::create_dir(path) {
                Ok(()) => break,
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                    if age(path).is_some_and(|age| age > STALE) {
                        eprintln!("vm: taking over a stale lock held by {}", holder(path));
                        let _ = fs::remove_dir_all(path);
                        continue;
                    }
                    if start.elapsed() >= wait {
                        return Err(io::Error::new(
                            ErrorKind::WouldBlock,
                            format!("the VM lock is held by {}", holder(path)),
                        ));
                    }
                    if !noted {
                        eprintln!("vm: waiting for the lock held by {}", holder(path));
                        noted = true;
                    }
                    thread::sleep(POLL.min(wait.saturating_sub(start.elapsed())));
                }
                Err(error) => return Err(error),
            }
        }
        let since = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |at| at.as_secs());
        let line = format!("{who} pid {} since unix {since}", std::process::id());
        if let Err(error) = fs::write(path.join("owner"), format!("{line}\n")) {
            let _ = fs::remove_dir_all(path);
            return Err(error);
        }
        Ok(Self {
            path: path.to_owned(),
            line,
        })
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        if holder(&self.path) == self.line {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

#[derive(Debug)]
pub struct Warm {
    pub restarted: bool,
    pub elapsed: Duration,
    pub ip: String,
}

#[derive(Deserialize)]
struct Listed {
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "Running", default)]
    running: bool,
}

pub struct Vm<R> {
    run: R,
    pub name: String,
    pub user: String,
    pub uid: u32,
    pub share: PathBuf,
    pub lock: PathBuf,
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

fn text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

impl<R: Run> Vm<R> {
    pub fn new(run: R, share: PathBuf, lock: PathBuf) -> Self {
        let var =
            |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.into());
        Self {
            run,
            name: var("CARRY_VM", "carry-play"),
            user: var("CARRY_VM_USER", "admin"),
            uid: var("CARRY_VM_UID", "501").parse().unwrap_or(501),
            share,
            lock,
        }
    }

    fn tart(&mut self, args: &[&str]) -> io::Result<Output> {
        let args = args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        self.run.output("tart", &args)
    }

    pub fn running(&mut self) -> io::Result<bool> {
        let listed = self.tart(&["list", "--format", "json"])?;
        if !listed.status.success() {
            return Err(io::Error::other("tart list failed"));
        }
        let machines: Vec<Listed> =
            serde_json::from_slice(&listed.stdout).map_err(io::Error::other)?;
        Ok(machines
            .iter()
            .any(|machine| machine.name == self.name && machine.running))
    }

    pub fn ip(&mut self, wait: Duration) -> io::Result<String> {
        let seconds = wait.as_secs().max(1).to_string();
        let name = self.name.clone();
        let found = self.tart(&["ip", "--wait", &seconds, &name])?;
        if found.status.success() && !text(&found).is_empty() {
            Ok(text(&found))
        } else {
            Err(io::Error::other(format!("no IP for VM {}", self.name)))
        }
    }

    pub fn ssh(&mut self, ip: &str, command: &str) -> io::Result<Output> {
        let mut args = SSH.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        args.push(format!("{}@{ip}", self.user));
        args.push(command.to_owned());
        self.run.output("ssh", &args)
    }

    pub fn shared(&mut self, ip: &str) -> io::Result<bool> {
        let check = format!("test -d {}", quoted(&format!("{GUEST_ROOT}/jobs")));
        Ok(self.ssh(ip, &check)?.status.success())
    }

    pub fn guest_with(
        &mut self,
        ip: &str,
        args: &[&str],
        env: &[(&str, String)],
    ) -> io::Result<Output> {
        let env = env
            .iter()
            .filter(|(name, value)| {
                !name.is_empty()
                    && name.chars().all(|c| c.is_ascii_uppercase() || c == '_')
                    && !value.contains('\n')
            })
            .collect::<Vec<_>>();
        let reads = (0..env.len())
            .map(|at| format!("read -r v{at};"))
            .collect::<Vec<_>>()
            .join(" ");
        let sets = env
            .iter()
            .enumerate()
            .map(|(at, (name, _))| format!("[ -n \"$v{at}\" ] && set -- \"$@\" {name}=\"$v{at}\";"))
            .collect::<Vec<_>>()
            .join(" ");
        let command = args
            .iter()
            .map(|arg| quoted(arg))
            .collect::<Vec<_>>()
            .join(" ");
        let script = format!(
            "{reads} set --; {sets} exec sudo -n launchctl asuser {uid} sudo -n -u {user} env HOME=/Users/{user} \"$@\" {command}",
            uid = self.uid,
            user = self.user,
        );
        let input = env
            .iter()
            .map(|(_, value)| format!("{value}\n"))
            .collect::<String>();
        let mut ssh = SSH.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        ssh.push(format!("{}@{ip}", self.user));
        ssh.push(script);
        self.run.feed("ssh", &ssh, input.as_bytes())
    }

    pub fn as_user(&self, args: &[&str]) -> String {
        let command = args
            .iter()
            .map(|arg| quoted(arg))
            .collect::<Vec<_>>()
            .join(" ");
        format!(
            "sudo -n launchctl asuser {uid} sudo -n -u {user} env HOME=/Users/{user} {command}",
            uid = self.uid,
            user = self.user,
        )
    }

    pub fn guest(&mut self, ip: &str, args: &[&str]) -> io::Result<Output> {
        let command = self.as_user(args);
        self.ssh(ip, &command)
    }

    pub fn ensure(&mut self, who: &str, wait: Duration) -> io::Result<Warm> {
        let start = Instant::now();
        fs::create_dir_all(self.share.join("jobs"))?;
        if let Some(ip) = self.warm()? {
            return Ok(Warm {
                restarted: false,
                elapsed: start.elapsed(),
                ip,
            });
        }
        let _lock = Lock::acquire(&self.lock, who, wait)?;
        if let Some(ip) = self.warm()? {
            return Ok(Warm {
                restarted: false,
                elapsed: start.elapsed(),
                ip,
            });
        }
        if self.running()? {
            let name = self.name.clone();
            if !self.tart(&["stop", &name])?.status.success() {
                return Err(io::Error::other(format!("tart stop {name} failed")));
            }
        }
        let args = vec![
            "run".to_owned(),
            self.name.clone(),
            "--no-graphics".to_owned(),
            format!("--dir={SHARE}:{}", self.share.display()),
        ];
        let log = self
            .lock
            .parent()
            .unwrap_or(Path::new("."))
            .join(format!("{}.log", self.name));
        self.run.detach("tart", &args, &log)?;
        let booted = Instant::now();
        while booted.elapsed() < BOOT {
            if let Ok(ip) = self.ip(Duration::from_secs(5))
                && self.shared(&ip)?
            {
                return Ok(Warm {
                    restarted: true,
                    elapsed: start.elapsed(),
                    ip,
                });
            }
            thread::sleep(POLL);
        }
        Err(invalid(format!(
            "{} did not come back with the shared folder",
            self.name
        )))
    }

    fn warm(&mut self) -> io::Result<Option<String>> {
        if !self.running()? {
            return Ok(None);
        }
        let Ok(ip) = self.ip(Duration::from_secs(10)) else {
            return Ok(None);
        };
        Ok(self.shared(&ip)?.then_some(ip))
    }
}
