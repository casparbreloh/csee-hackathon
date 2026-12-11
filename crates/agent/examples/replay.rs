use carry_agent::{Context, OpenAI, Trace, model_name};
use std::{error::Error, io};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let context: Context = serde_json::from_reader(io::stdin().lock())?;
    let client = OpenAI::from_env()?;
    let (decision, trace) = Trace::decide(&client, &model_name(), &context).await;
    if let Err(error) = trace.export_if_configured().await {
        eprintln!("{error}");
    }
    let decision = decision?;
    println!("{}", serde_json::to_string(&decision)?);
    Ok(())
}
