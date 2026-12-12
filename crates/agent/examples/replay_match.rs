use carry_agent::{MatchContext, Matcher, model_name, openai_client};
use std::{error::Error, io};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let context: MatchContext = serde_json::from_reader(io::stdin().lock())?;
    let index = match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => Matcher::Identity.select(&context).await?,
        [flag] if flag == "--live" => {
            Matcher::Description {
                client: &openai_client()?,
                model: &model_name(),
            }
            .select(&context)
            .await?
        }
        _ => return Err("Usage: replay_match [--live]".into()),
    };
    println!(
        "{}",
        serde_json::json!({"selection": index.map_or(0, |i| i + 1)})
    );
    Ok(())
}
