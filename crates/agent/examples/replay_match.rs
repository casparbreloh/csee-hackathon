use carry_agent::{MatchContext, match_example, model_name, openai_client};
use std::{error::Error, io, ops::ControlFlow};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let context: MatchContext = serde_json::from_reader(io::stdin().lock())?;
    let index = match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => match context.local_match() {
            ControlFlow::Break(result) => result,
            ControlFlow::Continue(()) => {
                return Err("No exact match. Pass --live for model matching.".into());
            }
        },
        [flag] if flag == "--live" => {
            match_example(&openai_client()?, &model_name(), &context).await?
        }
        _ => return Err("Usage: replay_match [--live]".into()),
    };
    println!(
        "{}",
        serde_json::json!({"selection": index.map_or(0, |i| i + 1)})
    );
    Ok(())
}
