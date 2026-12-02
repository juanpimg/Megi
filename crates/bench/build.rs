use std::process::Command;

fn main() {
    let rustc = Command::new("rustc")
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| String::from("rustc unknown"));
    println!("cargo:rustc-env=BENCH_RUSTC_VERSION={rustc}");
}
