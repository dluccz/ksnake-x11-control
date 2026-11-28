use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    slint_build::compile("ui/app.slint").expect("Failed to compile Slint UI");

    println!("cargo:rerun-if-changed=icons/app.rc");
    println!("cargo:rerun-if-changed=icons/site_favicon.ico");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "windows" {
        let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
        let res_obj = out_dir.join("ksnake_x11_icon.o");
        let status = Command::new("windres")
            .args([
                "icons/app.rc",
                "-O",
                "coff",
                "-o",
                res_obj.to_str().expect("valid utf-8 path"),
            ])
            .status();
        match status {
            Ok(s) if s.success() => {
                println!("cargo:rustc-link-arg-bins={}", res_obj.display());
            }
            Ok(s) => {
                println!(
                    "cargo:warning=windres exited with status {} while embedding exe icon",
                    s
                );
            }
            Err(e) => {
                println!(
                    "cargo:warning=windres not available to embed exe icon: {}",
                    e
                );
            }
        }
    }
}
