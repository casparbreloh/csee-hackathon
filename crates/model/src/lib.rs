pub use rig_core::providers::openai::OpenAI;
use rig_core::providers::openai::OpenAIConfig;
use std::{env, error::Error, path::Path, process::Command};

pub fn openai_client() -> Result<OpenAI, Box<dyn Error>> {
    if env::var_os("OPENAI_API_KEY").is_some() || env::var_os("OPENAI_BASE_URL").is_some() {
        return Ok(OpenAI::from_env()?);
    }
    Ok(project_openai_config(&env::current_dir()?)?.client())
}

pub fn model_name() -> String {
    env::var("CARRY_MODEL")
        .ok()
        .or_else(|| {
            project_setting(&env::current_dir().ok()?, "CARRY_MODEL")
                .ok()
                .flatten()
        })
        .filter(|value| !value.trim().is_empty())
        .map_or_else(|| "gpt-6-luna".into(), |value| value.trim().into())
}

pub fn project_openai_config(directory: &Path) -> Result<OpenAIConfig, Box<dyn Error>> {
    let key = project_setting(directory, "OPENAI_API_KEY")?
        .ok_or("Missing OPENAI_API_KEY in the main checkout’s .env")?;
    Ok(OpenAIConfig::new(key))
}

fn project_setting(directory: &Path, setting: &str) -> Result<Option<String>, Box<dyn Error>> {
    let output = Command::new("git")
        .current_dir(directory)
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()?;
    if !output.status.success() {
        return Err("Set OPENAI_API_KEY or run from the Carry checkout".into());
    }
    let common = String::from_utf8(output.stdout)?;
    let root = Path::new(common.trim_end())
        .parent()
        .ok_or("Missing main checkout")?;
    let entries = dotenvy::from_path_iter(root.join(".env"))
        .map_err(|_| "Set OPENAI_API_KEY or add it to the main checkout’s .env")?;
    for entry in entries {
        let (name, value) = entry.map_err(|_| "Invalid main checkout .env")?;
        if name == setting && !value.trim().is_empty() {
            return Ok(Some(value));
        }
    }
    Ok(None)
}
