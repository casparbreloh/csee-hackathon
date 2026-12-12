use carry_agent::{Context, Trace, openai};
use std::{error::Error, io};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let context: Context = serde_json::from_reader(io::stdin().lock())?;
    let (client, model) = openai()?;
    let (decision, trace) = Trace::decide(&client, &model, &context).await;
    if let Err(error) = trace.export_if_configured().await {
        eprintln!("{error}");
    }
    let decision = decision.map_err(|error| error.to_string())?;
    println!("{}", serde_json::to_string(&decision)?);
    Ok(())
}
