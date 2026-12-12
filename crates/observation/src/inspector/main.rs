use carry_observation::{
    capture::CaptureOptions, inspector::Inspector, request_profiles::RequestProfiles,
};
use std::path::PathBuf;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let mut assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("inspector/dist");
    let mut port = 8787;
    let mut options = CaptureOptions::default();
    let mut profiles = None;
    while let Some(arg) = args.next() {
        match arg.to_str().ok_or("invalid option encoding")? {
            "--port" => {
                port = args
                    .next()
                    .ok_or("missing port")?
                    .to_str()
                    .ok_or("invalid port encoding")?
                    .parse()?
            }
            "--assets" => assets = args.next().ok_or("missing asset directory")?.into(),
            "--request-permission" => options.request_permission = true,
            "--purchase-selections" => options.purchase_selections = true,
            "--profiles" => {
                if profiles.is_some() {
                    return Err("--profiles can only be supplied once".into());
                }
                profiles = Some(PathBuf::from(
                    args.next().ok_or("missing path for --profiles")?,
                ));
            }
            "--help" | "-h" => {
                println!(
                    "observation-inspector [--port N] [--assets DIRECTORY] [--request-permission] [--purchase-selections] [--profiles PATH]"
                );
                return Ok(());
            }
            arg => return Err(format!("unknown argument: {arg}").into()),
        }
    }
    if let Some(path) = profiles {
        options.request_profiles = RequestProfiles::load(&path)?;
        options.purchase_selections = true;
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
    let inspector = Inspector::for_capture(&options);
    let router = inspector.router(address, assets, Some(options));
    println!("Observation inspector: http://{address}/");
    axum::serve(listener, router).await?;
    Ok(())
}
