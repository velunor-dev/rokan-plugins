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
fn run_command_takes_a_source_version() {
    let tmp = tempfile::tempdir().unwrap();
    let api = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/api");
    let toml = std::fs::read_to_string(api.join("package/plugin.toml"))
        .unwrap()
        .replace("0.1.0", "0.1.1");
    let source = "[packages]\ndnf = [\"demo\"]\n[[sources]]\nmanager = \"dnf\"\nurl = \"https://example.com\"\n\
                  key = \"k\"\npackages = [\"demo\"]\ntake = [\"demo\"]\nreleases = { 9 = [\"18\"] }\n";
    let server = "export function install(ctx) { rokan.log(ctx.source_version); }";
    std::fs::write(tmp.path().join("server.js"), server).unwrap();
    for (manifest, expected) in [
        (format!("{toml}{source}"), (Some(0), "18\n", "{\"ok\":null}\n")),
        (
            toml,
            (
                Some(1),
                "",
                "{\"error\":{\"kind\":\"args\",\"message\":\"--source-version is only for a plugin with [[sources]]\"}}\n",
            ),
        ),
    ] {
        std::fs::write(tmp.path().join("plugin.toml"), manifest).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_rokan-plugin"))
            .args(["run", "--source-version", "18", "--data"])
            .arg(tmp.path().join("data"))
            .arg(tmp.path())
            .arg("install")
            .output()
            .unwrap();
        let text = |bytes| String::from_utf8_lossy(bytes).into_owned();
        assert_eq!(
            (
                out.status.code(),
                text(&out.stderr).as_str(),
                text(&out.stdout).as_str()
            ),
            expected
        );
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
