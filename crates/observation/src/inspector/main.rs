use carry_observation::{capture::CaptureOptions, inspector::Inspector};
use std::path::PathBuf;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("inspector/dist");
    let mut port = 8787;
    let mut options = CaptureOptions::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--port" => port = args.next().ok_or("missing port")?.parse()?,
            "--assets" => assets = args.next().ok_or("missing asset directory")?.into(),
            "--request-permission" => options.request_permission = true,
            "--purchase-selections" => options.purchase_selections = true,
            "--help" | "-h" => {
                println!(
                    "observation-inspector [--port N] [--assets DIRECTORY] [--request-permission] [--purchase-selections]"
                );
                return Ok(());
            }
            _ => return Err(format!("unknown argument: {arg}").into()),
        }
    }
    if !assets.join("index.html").is_file() {
        return Err(format!(
            "Inspector assets missing at {}; build the frontend first",
            assets.display()
        )
        .into());
    }
    let listener = Inspector::listen(port).await?;
    let address = listener.local_addr()?;
    let inspector = if options.purchase_selections {
        Inspector::purchase()
    } else {
        Inspector::new()
    };
    let router = inspector.router(address, assets, Some(options));
    println!("Observation inspector: http://{address}/");
    axum::serve(listener, router).await?;
    Ok(())
}
