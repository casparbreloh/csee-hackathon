mod companion;
#[cfg(target_os = "macos")]
mod macos;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args == ["--help"] || (cfg!(target_os = "macos") && args.is_empty()) {
        println!("Carry · Review a suggestion, press Tab to accept or Escape to dismiss.");
        #[cfg(target_os = "macos")]
        println!(
            "  --shell --live CONFIG | --shell PATH...   Watch from the menu bar\n  --finder (uses a model) | --numbers | --both | --probe-d6 | --text-probe\n  --preview FILE | --offer FILE | --suggest FILE"
        );
        println!("  --companion         Open the local text companion");
        println!("  --ai                Draft from your typed request with one model call");
        println!("  --browser SESSION   Choose a field in a named Agent Browser session");
        println!("  --tree PATH | --snap PATH   Render offline without touching other apps");
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    if let Some(mode) = macos::parse(&args)? {
        return tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(macos::run(mode));
    }
    let mut args = args.into_iter().peekable();
    args.next_if(|arg| arg == "--companion");
    companion::run(args)
}
