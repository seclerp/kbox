use std::path::PathBuf;
use std::process::Command;
#[allow(dead_code)]
#[path = "../kbox-core/src/env.rs"]
mod env;

use env::{KBOX_COMPILED_DAEMON_BIN, KBOX_SKIP_DAEMON_BUILD};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let protoc_path = protoc_bin_vendored::protoc_bin_path()?;
    // SAFETY: In build.rs before any threads are spawned, setting PROTOC env var is safe.
    unsafe {
        std::env::set_var("PROTOC", protoc_path);
    }

    tonic_build::configure().compile_protos(&["../proto/daemon.proto"], &["../proto"])?;
    println!("cargo:rerun-if-changed=../proto/daemon.proto");

    if std::env::var(KBOX_SKIP_DAEMON_BUILD).is_err() {
        build_daemon_dist()?;
    }

    println!("cargo:rerun-if-changed=../kbox-daemon/build.gradle.kts");
    println!("cargo:rerun-if-changed=../kbox-daemon/src");

    Ok(())
}

fn build_daemon_dist() -> Result<(), Box<dyn std::error::Error>> {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?);
    let daemon_dir = manifest_dir.join("../kbox-daemon");
    let gradlew_name = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "gradlew"
    };
    let gradlew = daemon_dir.join(gradlew_name);

    if gradlew.exists() {
        let mut cmd = if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.arg("/C").arg(&gradlew);
            c
        } else {
            Command::new(&gradlew)
        };

        let status = cmd
            .arg("installDist")
            .arg("--quiet")
            .current_dir(&daemon_dir)
            .status()?;

        if !status.success() {
            return Err(format!("Gradle build failed with exit code: {:?}", status.code()).into());
        }

        let bin_name = if cfg!(windows) {
            "kbox-daemon.bat"
        } else {
            "kbox-daemon"
        };
        let bin_path = daemon_dir
            .join("build/install/kbox-daemon/bin")
            .join(bin_name);

        if bin_path.exists() {
            println!(
                "cargo:rustc-env={}={}",
                KBOX_COMPILED_DAEMON_BIN,
                bin_path.display()
            );
        }
    }

    Ok(())
}
