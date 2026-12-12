mod companion;
#[cfg(target_os = "macos")]
mod macos;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args == ["--help"] {
        println!(
            "Carry opens a local text companion. Review before inserting with Tab. Escape dismisses."
        );
        println!("  --ai                Draft from your typed request with one model call");
        println!("  --browser SESSION   Choose a field in a named Agent Browser session");
        println!("  --tree PATH | --snap PATH   Render offline without touching other apps");
        #[cfg(target_os = "macos")]
        println!(
            "macOS demos and workflows\n  --finder | --numbers [--card] | --both [--card] | --probe-d6 | --text-probe\n  --preview FILE | --offer FILE | --suggest FILE\n  --shell --live CONFIG | --shell PATH..."
        );
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    if let Some(mode) = macos::parse(&args)? {
        return tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(macos::run(mode));
    }
    companion::run(args.into_iter())
}
