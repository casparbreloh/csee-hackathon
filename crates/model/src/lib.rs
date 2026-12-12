mod responses;

pub use responses::completed_openai_text;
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
        .or_else(|| project_settings(&env::current_dir().ok()?).ok()?.model)
        .filter(|value| !value.trim().is_empty())
        .map_or_else(|| "gpt-6-luna".into(), |value| value.trim().into())
}

pub fn project_openai_config(directory: &Path) -> Result<OpenAIConfig, Box<dyn Error>> {
    let settings = project_settings(directory)?;
    let key = settings
        .api_key
        .ok_or("Missing OPENAI_API_KEY in the main checkout’s .env")?;
    let config = OpenAIConfig::new(key);
    Ok(match settings.base_url {
        Some(url) => config.with_base_url(url.trim()),
        None => config,
    })
}

#[derive(Default)]
struct ProjectSettings {
    api_key: Option<String>,
    base_url: Option<String>,
    model: Option<String>,
}

fn project_settings(directory: &Path) -> Result<ProjectSettings, Box<dyn Error>> {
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
    let mut settings = ProjectSettings::default();
    for entry in entries {
        let (name, value) = entry.map_err(|_| "Invalid main checkout .env")?;
        if value.trim().is_empty() {
            continue;
        }
        let setting = match name.as_str() {
            "OPENAI_API_KEY" => &mut settings.api_key,
            "OPENAI_BASE_URL" => &mut settings.base_url,
            "CARRY_MODEL" => &mut settings.model,
            _ => continue,
        };
        setting.get_or_insert(value);
    }
    Ok(settings)
}
