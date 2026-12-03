//! Explicit native-store checks; use only UUID-scoped synthetic entries.
use db_core::{Credentials, NativeSecrets, Profile, SecretStore};
use std::{
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[test]
#[ignore = "native macOS/Windows store; creates and removes only a synthetic UUID entry"]
fn native_secret_survives_fresh_process() {
    let key = Profile::default().credential_key();
    let value = format!("synthetic-{}", uuid::Uuid::new_v4());
    let run = |phase: &str| {
        let mut process = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "native_secret_child"])
            .env("DB_NATIVE_SECRET_PROBE_KEY", &key)
            .env("DB_NATIVE_SECRET_PROBE_VALUE", &value)
            .env("DB_NATIVE_SECRET_PROBE_PHASE", phase)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(status) = process.try_wait().unwrap() {
                return status.success();
            }
            if Instant::now() >= deadline {
                process.kill().unwrap();
                process.wait().unwrap();
                return false;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    };
    let written = run("write");
    let read_in_new_process = written && run("read");
    // Cleanup uses the same binary identity and exact synthetic key even on failure.
    let deleted = run("delete");
    assert!(written, "native write failed or OS authorization timed out");
    assert!(
        read_in_new_process,
        "new process could not retrieve synthetic credential"
    );
    assert!(deleted, "synthetic credential cleanup failed");
}

#[test]
#[ignore = "helper subprocess, invoked only by native_secret_survives_fresh_process"]
fn native_secret_child() {
    let key = std::env::var("DB_NATIVE_SECRET_PROBE_KEY").expect("synthetic key required");
    let value = std::env::var("DB_NATIVE_SECRET_PROBE_VALUE").expect("synthetic value required");
    let prefix = key.split(':').next().unwrap();
    assert!(uuid::Uuid::parse_str(prefix).is_ok() && key.len() == 101);
    let store = NativeSecrets;
    match std::env::var("DB_NATIVE_SECRET_PROBE_PHASE")
        .unwrap()
        .as_str()
    {
        "write" => {
            assert!(store.get(&key).unwrap().is_none());
            store.set(&key, &Credentials::new(value)).unwrap();
        }
        "read" => assert!(
            store.get(&key).unwrap().unwrap().expose() == value,
            "synthetic secret mismatch"
        ),
        "delete" => {
            store.delete(&key).unwrap();
            assert!(store.get(&key).unwrap().is_none());
        }
        _ => panic!("unknown probe phase"),
    }
}
