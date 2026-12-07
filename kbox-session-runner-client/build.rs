use std::path::PathBuf;
use std::process::Command;
#[allow(dead_code)]
#[path = "../kbox-core/src/env.rs"]
mod env;

use env::{KBOX_COMPILED_SESSION_RUNNER_BIN, KBOX_SKIP_SESSION_RUNNER_BUILD};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::var(KBOX_SKIP_SESSION_RUNNER_BUILD).is_err() {
        build_session_runner_dist()?;
    }

    println!("cargo:rerun-if-changed=../kbox-session-runner/build.gradle.kts");
    println!("cargo:rerun-if-changed=../kbox-session-runner/src");

    Ok(())
}

fn build_session_runner_dist() -> Result<(), Box<dyn std::error::Error>> {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?);
    let runner_dir = manifest_dir.join("../kbox-session-runner");
    let gradlew_name = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "gradlew"
    };
    let gradlew = runner_dir.join(gradlew_name);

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
            .current_dir(&runner_dir)
            .status()?;

        if !status.success() {
            return Err(format!("Gradle build failed with exit code: {:?}", status.code()).into());
        }

        let bin_name = if cfg!(windows) {
            "kbox-session-runner.bat"
        } else {
            "kbox-session-runner"
        };
        let bin_path = runner_dir
            .join("build/install/kbox-session-runner/bin")
            .join(bin_name);

        if bin_path.exists() {
            println!(
                "cargo:rustc-env={}={}",
                KBOX_COMPILED_SESSION_RUNNER_BIN,
                bin_path.display()
            );
        }
    }

    Ok(())
}
