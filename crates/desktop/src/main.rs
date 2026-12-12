#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "macos")]
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    macos::run().await
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!(
        "The desktop demo requires macOS. Run the carry-agent replay example on this platform."
    );
}
