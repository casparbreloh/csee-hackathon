use carry_agent::{MatchContext, Matcher, model_name, openai_client};
use std::{error::Error, io};

const USAGE: &str = "Usage: replay_match [--live [--identity KEY]...]";

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let context: MatchContext = serde_json::from_reader(io::stdin().lock())?;
    let index = match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => Matcher::Identity.select(&context).await,
        [flag, args @ ..] if flag == "--live" => {
            let mut identity = Vec::new();
            for pair in args.chunks(2) {
                match pair {
                    [option, key] if option == "--identity" && !key.starts_with("--") => {
                        identity.push(key.as_str());
                    }
                    _ => return Err(USAGE.into()),
                }
            }
            Matcher::Description {
                client: &openai_client()?,
                model: &model_name(),
                identity: &identity,
            }
            .select(&context)
            .await
        }
        _ => return Err(USAGE.into()),
    }
    .map_err(|error| error.to_string())?;
    println!(
        "{}",
        serde_json::json!({"selection": index.map_or(0, |i| i + 1)})
    );
    Ok(())
}
