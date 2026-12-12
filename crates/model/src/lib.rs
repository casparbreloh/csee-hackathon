pub mod json;
mod responses;

pub use responses::{
    Chunk, Output, Response, Screenshot, Streaming, respond, respond_seeing, stream_seeing, warm,
};
pub use rig_core::providers::openai::OpenAI;
use rig_core::providers::openai::OpenAIConfig;
use std::{env, error::Error, path::Path, process::Command};

pub fn openai() -> Result<(OpenAI, String), Box<dyn Error>> {
    let model = env::var("CARRY_MODEL").ok();
    let (client, model) =
        if env::var_os("OPENAI_API_KEY").is_some() || env::var_os("OPENAI_BASE_URL").is_some() {
            let client = OpenAI::from_env()?;
            let model = model.or_else(|| project_settings(&env::current_dir().ok()?).ok()?.model);
            (client, model)
        } else {
            let (config, configured) = project_openai_config(&env::current_dir()?)?;
            (config.client(), model.or(configured))
        };
    let name = model
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("gpt-6-luna");
    Ok((client, name.into()))
}

pub fn forwarded() -> Vec<(&'static str, String)> {
    let project = env::current_exe()
        .ok()
        .and_then(|exe| project_settings(exe.parent()?).ok())
        .or_else(|| project_settings(&env::current_dir().ok()?).ok())
        .unwrap_or_default();
    [
        ("OPENAI_API_KEY", project.api_key),
        ("OPENAI_BASE_URL", project.base_url),
        ("CARRY_MODEL", project.model),
    ]
    .into_iter()
    .filter_map(|(name, fallback)| {
        let value = env::var(name).ok().filter(|value| !value.trim().is_empty());
        Some((name, value.or(fallback)?))
    })
    .chain(
        [
            "CARRY_OPERATOR_MODEL",
            "CARRY_OPERATOR_EFFORT",
            "CARRY_OPERATOR_STEPS",
            "CARRY_OPERATOR_SECONDS",
            "CARRY_OPERATOR_SETTLE",
        ]
        .into_iter()
        .filter_map(|name| Some((name, env::var(name).ok()?))),
    )
    .collect()
}

pub fn project_openai_config(
    directory: &Path,
) -> Result<(OpenAIConfig, Option<String>), Box<dyn Error>> {
    let settings = project_settings(directory)?;
    let key = settings
        .api_key
        .ok_or("Missing OPENAI_API_KEY in the main checkout’s .env")?;
    let config = OpenAIConfig::new(key);
    let config = match settings.base_url {
        Some(url) => config.with_base_url(url.trim()),
        None => config,
    };
    Ok((config, settings.model))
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
