use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/capture/infra/macos.swift");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let helper = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("carry-observation-macos");
    let output = Command::new("xcrun")
        .args(["swiftc", "-O", "src/capture/infra/macos.swift", "-o"])
        .arg(&helper)
        .output()
        .expect("macOS capture requires Xcode Command Line Tools (xcrun swiftc)");
    assert!(
        output.status.success(),
        "macOS observation helper compilation failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    println!(
        "cargo:rustc-env=CARRY_MACOS_CAPTURE_HELPER={}",
        helper.display()
    );
}
