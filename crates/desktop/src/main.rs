mod companion;
#[cfg(target_os = "macos")]
mod macos;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let command = args.next();
    if command.as_deref() == Some("--companion") {
        return companion::run(args);
    }

    #[cfg(target_os = "macos")]
    return tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(macos::run());

    #[cfg(not(target_os = "macos"))]
    if command.is_none() {
        companion::run(args)
    } else {
        Err("Use carry-desktop --companion [--ai] on this platform".into())
    }
}
