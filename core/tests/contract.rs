//! Runs the contract cases in tests/api (see its README) through `call::call` with `contract-child` as the engine, so
//! log entries are compared as the structured messages the engine sends. The cases live in `../tests/api` from this
//! crate, in this repository and wherever the crate is vendored with them, so every host runs the same file.
//! Calls marked `host` act on the machine (root, systemctl, files outside the data directory). They run only as root
//! on Linux with ROKAN_CONTRACT_DISPOSABLE=1, which only a throwaway container should set; otherwise they are skipped
//! and listed on stderr, written past the test harness's capture, as are calls skipped for `not_on`.

use rokan_plugin_core::call::{self, Ctx, Function, Kind, Request};
use rokan_plugin_core::manifest::Manifest;
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

fn api() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/api")
}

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

fn disposable() -> bool {
    cfg!(target_os = "linux")
        && unsafe { libc::geteuid() } == 0
        && std::env::var("ROKAN_CONTRACT_DISPOSABLE").as_deref() == Ok("1")
}

/// One call as a host makes it: the manifest and argument checks, the managed services stopped first when asked, then
/// the function. Returns the `{"ok"}` or `{"error"}` reply and the log entries.
fn run(package: &Path, data: &Path, call: &Value) -> (Value, Vec<String>) {
    let mut logs = Vec::new();
    let args = |message: String| call::Error {
        kind: Kind::Args,
        message,
    };
    let mut result = || {
        let manifest = Manifest::from_json(&std::fs::read(package.join("plugin.json")).unwrap()).map_err(args)?;
        let errors = manifest.validate();
        if !errors.is_empty() {
            return Err(args(format!("plugin.toml: {}", errors.join("; "))));
        }
        let function = Function::parse(call["call"].as_str().unwrap()).map_err(args)?;
        let given = (!call["args"].is_null()).then_some(&call["args"]);
        let (given, limit) = call::check_call(&manifest, &function, given).map_err(args)?;
        let old_version = call["old_version"].as_str().map(str::to_owned);
        let stop_services = call["stop_services"] == true;
        call::check_options(&function, old_version.as_deref(), stop_services).map_err(args)?;
        let source_version = call["source_version"].as_str().map(str::to_owned);
        let ctx = Ctx::new(
            &manifest,
            package.to_path_buf(),
            data.to_path_buf(),
            old_version,
            source_version,
        );
        if stop_services {
            call::stop_services(&manifest, &ctx, &mut |line| logs.push(line))?;
        }
        let request = Request {
            dir: package.to_path_buf(),
            function: function.name(),
            ctx,
            args: given,
            seconds: limit.as_secs(),
        };
        let engine = Path::new(env!("CARGO_BIN_EXE_contract-child"));
        call::call(engine, &manifest, request, &|| false, &mut |line| logs.push(line))
    };
    let reply = match result() {
        Ok(value) => json!({ "ok": value }),
        Err(error) => json!({ "error": error }),
    };
    (reply, logs)
}

#[test]
fn contract_cases() {
    let api = api();
    let mut cases: Vec<PathBuf> = std::fs::read_dir(api.join("cases"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "js"))
        .collect();
    cases.sort();
    assert!(cases.len() >= 10, "cases found: {}", cases.len());
    let manager = call::package_manager().unwrap_or("none");
    let mut failures = Vec::new();
    let mut skipped = Vec::new();
    let mut ran = 0;
    for case in &cases {
        let name = case.file_stem().unwrap().to_str().unwrap();
        let unique = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let fill = |path: &Path| {
            std::fs::read_to_string(path)
                .unwrap()
                .replace("@RUN@", &format!("{}-{unique}", std::process::id()))
        };
        let tmp = std::env::temp_dir().join(format!("rokan-contract-{}-{unique}", std::process::id()));
        let package = tmp.join("package");
        copy_dir(&api.join("package"), &package);
        let own = case.with_extension("plugin.json");
        let manifest = if own.exists() {
            own
        } else {
            api.join("package/plugin.json")
        };
        std::fs::write(package.join("plugin.json"), fill(&manifest)).unwrap();
        std::fs::write(package.join("server.js"), fill(case)).unwrap();
        let data = tmp.join("data");
        std::fs::create_dir(&data).unwrap();
        std::fs::set_permissions(&data, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        let (package, data) = (package.canonicalize().unwrap(), data.canonicalize().unwrap());
        let calls: Vec<Value> = serde_json::from_str(&fill(&case.with_extension("json"))).unwrap();
        for (i, call) in calls.iter().enumerate() {
            let not_here = call["not_on"]
                .as_array()
                .is_some_and(|list| list.iter().any(|m| m == manager));
            if call["host"] == true && !disposable() || not_here {
                skipped.push(format!("{name}[{i}]"));
                continue;
            }
            let started = Instant::now();
            let (reply, logs) = run(&package, &data, call);
            let elapsed = started.elapsed().as_secs_f64();
            ran += 1;
            let mut wrong = Vec::new();
            if let Some(ok) = call.get("ok")
                && reply.get("ok") != Some(ok)
            {
                wrong.push(format!("expected ok {ok}"));
            }
            if let Some(error) = call.get("error") {
                let got = &reply["error"];
                if got["kind"] != error["kind"]
                    || (error.get("message").is_some() && got["message"] != error["message"])
                {
                    wrong.push(format!("expected error {error}"));
                }
            }
            if let Some(expected) = call.get("logs")
                && expected.as_array() != Some(&logs.iter().map(|l| Value::from(l.as_str())).collect())
            {
                wrong.push(format!("expected logs {expected}\n   got logs {logs:?}"));
            }
            if let Some(limit) = call["within"].as_f64()
                && elapsed > limit
            {
                wrong.push(format!("took {elapsed:.1} s, limit {limit} s"));
            }
            if !wrong.is_empty() {
                let mut shown = reply.to_string();
                if shown.len() > 4096 {
                    shown.truncate(shown.floor_char_boundary(4096));
                    shown.push('…');
                }
                failures.push(format!("{name}[{i}] got {shown}\n   {}", wrong.join("\n   ")));
                if call["setup"] == true {
                    failures.push(format!("{name}: setup failed, its remaining calls were not run"));
                    break;
                }
            }
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }
    if !skipped.is_empty() {
        writeln!(
            std::io::stderr(),
            "contract cases: {ran} calls run, {} skipped (host calls need root on Linux and \
             ROKAN_CONTRACT_DISPOSABLE=1; not_on: package manager {manager}): {}",
            skipped.len(),
            skipped.join(" ")
        )
        .unwrap();
    }
    assert!(
        failures.is_empty(),
        "{} of {ran} calls failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// tests/api/os-release.json: os-release texts and the `ctx.distro` (`ID`) and `ctx.distro_version` (`VERSION_ID`)
/// every implementation must read from them.
#[test]
fn os_release_cases() {
    let cases: Vec<Value> =
        serde_json::from_str(&std::fs::read_to_string(api().join("os-release.json")).unwrap()).unwrap();
    for case in &cases {
        let text = case["text"].as_str().unwrap();
        for key in ["ID", "VERSION_ID"] {
            assert_eq!(
                call::os_release(text, key).as_deref(),
                case[key].as_str(),
                "{key} in {text:?}"
            );
        }
    }
}
