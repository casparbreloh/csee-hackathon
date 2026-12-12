use std::{env, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=Info.plist");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let plist = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("Info.plist");
    println!(
        "cargo:rustc-link-arg-bin=carry-desktop=-Wl,-sectcreate,__TEXT,__info_plist,{}",
        plist.display()
    );
}
