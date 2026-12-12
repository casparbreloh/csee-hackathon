use carry_agent::live::LiveConfig;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

pub struct Launch {
    pub config: LiveConfig,
    pub file_root: PathBuf,
    pub inspector_port: Option<u16>,
}

impl Launch {
    pub fn from_env(config: Option<&Path>) -> io::Result<Self> {
        let port = env::var_os("CARRY_TRACE_INSPECTOR_PORT")
            .map(|value| {
                value
                    .to_str()
                    .and_then(|port| port.parse().ok())
                    .ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "CARRY_TRACE_INSPECTOR_PORT must be a port number (0–65535)",
                        )
                    })
            })
            .transpose()?;
        let root = env::var_os("CARRY_FILE_ROOT");
        Self::load(config, root.as_deref().map(Path::new), port)
    }

    pub fn load(
        config: Option<&Path>,
        file_root: Option<&Path>,
        port: Option<u16>,
    ) -> io::Result<Self> {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("live/all.json");
        let inspector_port = port.or_else(|| config.is_none().then_some(8787));
        let config = LiveConfig::load(config.unwrap_or(&manifest))?;
        let file_root = match file_root {
            Some(path) => {
                let root = fs::canonicalize(path)?;
                if !root.is_dir() {
                    return Err(io::Error::new(
                        io::ErrorKind::NotADirectory,
                        "CARRY_FILE_ROOT must be a directory",
                    ));
                }
                root
            }
            None => {
                let root = tempfile::Builder::new().prefix("carry-demo.").tempdir()?;
                let path = root.path().canonicalize()?;
                let _ = root.keep();
                path
            }
        };
        Ok(Self {
            config,
            file_root,
            inspector_port,
        })
    }
}
