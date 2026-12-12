#[cfg(target_os = "macos")]
mod macos;
mod web;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some("--activity") && args.next().as_deref() == Some("--browser") {
        let (Some(session), None) = (args.next(), args.next()) else {
            return Err("Usage: carry-desktop --activity --browser SESSION".into());
        };
        return web::run(&session);
    }
    desktop()
}

#[cfg(target_os = "macos")]
#[tokio::main(flavor = "current_thread")]
async fn desktop() -> Result<(), Box<dyn std::error::Error>> {
    macos::run().await
}

#[cfg(not(target_os = "macos"))]
fn desktop() -> Result<(), Box<dyn std::error::Error>> {
    eprintln!(
        "The desktop demo requires macOS. Run the carry-agent replay example on this platform."
    );
    Ok(())
}
