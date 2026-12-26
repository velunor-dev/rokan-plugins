//! How the `run` command prints a call's log entries and reply. The contract cases themselves run in the core crate
//! (`cargo test -p rokan-plugin-core --features engine`), through the same `call::call` that `run` uses.

use std::path::Path;
use std::process::Command;

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn run_command_prints_entries_then_the_reply() {
    let tmp = tempfile::tempdir().unwrap();
    let package = tmp.path().join("package");
    let api = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/api");
    copy_dir(&api.join("package"), &package);
    std::fs::copy(api.join("cases/log_entries.js"), package.join("server.js")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_rokan-plugin"))
        .arg("run")
        .arg("--data")
        .arg(tmp.path().join("data"))
        .arg(&package)
        .arg("actions.run")
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stderr), "first\nsecond\n3\n");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "{\"ok\":null}\n");
    assert!(out.status.success());
}
