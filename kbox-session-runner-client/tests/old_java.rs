//! Starting a session with a Java runtime older than 21 fails with an actionable error instead
//! of letting the JVM reject the runner classes with a raw `UnsupportedClassVersionError`.

#![cfg(unix)]

use kbox_core::CompilerEnvironment;
use kbox_session_runner_client::session::CompilerSession;
use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;

#[test]
fn starting_a_session_with_java_17_reports_that_java_21_is_required() {
    let dir = tempfile::tempdir().expect("tempdir");
    let lib = dir.path().join("dist/lib");
    std::fs::create_dir_all(&lib).expect("lib");
    std::fs::write(lib.join("kotlin-stdlib.klib"), "").expect("klib");
    std::fs::write(lib.join("compiler.jar"), "").expect("jar");
    let env = CompilerEnvironment::from_dist(dir.path().join("dist")).expect("env");

    let jdk = dir.path().join("jdk-17");
    let bin = jdk.join("bin");
    std::fs::create_dir_all(&bin).expect("bin");
    let java = bin.join("java");
    std::fs::write(
        &java,
        "#!/bin/sh\necho 'openjdk version \"17.0.12\" 2024-07-16' >&2\n",
    )
    .expect("write java");
    let mut permissions = std::fs::metadata(&java).expect("metadata").permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&java, permissions).expect("chmod");

    let previous = std::env::var_os("JAVA_HOME");
    // SAFETY: this integration test binary has a single test, so no other thread reads the
    // environment while it is changed.
    unsafe { std::env::set_var("JAVA_HOME", &jdk) };
    let started = CompilerSession::start(&env);
    restore_java_home(previous);

    let error = match started {
        Ok(session) => {
            let _ = session.close();
            panic!("Java 17 must be rejected before the runner starts");
        }
        Err(error) => error,
    };
    let message = error.to_string();
    assert!(message.contains("Java 21"), "{message}");
    assert!(message.contains("17.0.12"), "{message}");
    assert!(message.contains("JAVA_HOME"), "{message}");
}

fn restore_java_home(previous: Option<OsString>) {
    // SAFETY: see the single test above.
    unsafe {
        match previous {
            Some(value) => std::env::set_var("JAVA_HOME", value),
            None => std::env::remove_var("JAVA_HOME"),
        }
    }
}
