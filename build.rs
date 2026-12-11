use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=castforge.manifest");
    println!("cargo:rerun-if-changed=.git/HEAD");

    let commit = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string());
    println!("cargo:rustc-env=CASTFORGE_BUILD_COMMIT={}", commit);

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os == "windows" && target_env == "msvc" {
        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
        let manifest_path = std::path::Path::new(&manifest_dir).join("castforge.manifest");
        println!("cargo:rustc-link-arg-bin=castforge-native=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bin=castforge-native=/MANIFESTINPUT:{}",
            manifest_path.display()
        );
    }
}
