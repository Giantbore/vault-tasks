use std::{env, process::Command};
fn main() {
    println!("cargo:rerun-if-changed=src/apple.m");
    let out = env::var("OUT_DIR").unwrap();
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        _ => panic!("Unsupported Mac architecture"),
    };
    assert!(
        Command::new("xcrun")
            .args([
                "--sdk",
                "macosx",
                "clang",
                "-arch",
                arch,
                "-mmacosx-version-min=11.0",
                "-fobjc-arc",
                "-fblocks",
                "-O2",
                "-Wall",
                "-c",
                "src/apple.m",
                "-o"
            ])
            .arg(format!("{out}/apple.o"))
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("ar")
            .current_dir(&out)
            .args(["rcs", "libvtapple.a", "apple.o"])
            .status()
            .unwrap()
            .success()
    );
    println!("cargo:rustc-link-search=native={out}");
    println!("cargo:rustc-link-lib=static=vtapple");
    for framework in ["Foundation", "Security", "AppKit"] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}
