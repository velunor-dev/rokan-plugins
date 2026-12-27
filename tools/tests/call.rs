//! `call::call`, the parent side every host shares, where no contract case reaches: cancelling, time limits, the cap
//! on a line from the engine, what the parent makes of the engine's messages, and that the helper is killed and
//! reaped on every way out; and the services an official source names, which need a package manager to be set.
//! `rokan-plugin` is the engine (`rokan-plugin __js`), or a stand-in shell script.

use rokan_plugin_core::call::{self, Ctx, Kind, Request};
use rokan_plugin_core::manifest::Manifest;
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const ENGINE: &str = env!("CARGO_BIN_EXE_rokan-plugin");

/// A stand-in engine: a shell script with `body`.
fn fake(tmp: &Path, body: &str) -> PathBuf {
    let engine = tmp.join("engine");
    std::fs::write(&engine, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&engine, std::fs::Permissions::from_mode(0o755)).unwrap();
    engine
}

/// Waits up to 2 s for `pid` to be gone; only `ESRCH` counts as gone.
fn assert_gone(pid: libc::pid_t) {
    let gone = Instant::now() + Duration::from_secs(2);
    while unsafe { libc::kill(pid, 0) } == 0 {
        assert!(Instant::now() < gone, "{pid} outlived the call");
        std::thread::sleep(Duration::from_millis(20));
    }
    let error = std::io::Error::last_os_error();
    assert_eq!(error.raw_os_error(), Some(libc::ESRCH), "kill({pid}, 0): {error}");
}

/// tests/api/package with `server` as its server.js, and a data directory, both canonical.
fn package(tmp: &Path, server: &str) -> (Manifest, PathBuf, PathBuf) {
    let api = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/api/package");
    let (dir, data) = (tmp.join("package"), tmp.join("data"));
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::create_dir(&data).unwrap();
    for file in ["plugin.json", "helper.js", "sub/mod.js"] {
        std::fs::copy(api.join(file), dir.join(file)).unwrap();
    }
    std::fs::write(dir.join("server.js"), server).unwrap();
    let manifest = Manifest::from_json(&std::fs::read(dir.join("plugin.json")).unwrap()).unwrap();
    (manifest, dir.canonicalize().unwrap(), data.canonicalize().unwrap())
}

fn request(manifest: &Manifest, dir: &Path, data: &Path, function: &str) -> Request {
    Request {
        dir: dir.to_path_buf(),
        function: function.into(),
        ctx: Ctx::new(manifest, dir.to_path_buf(), data.to_path_buf(), None, None),
        args: Some(serde_json::json!({})),
        seconds: 30,
    }
}

#[test]
fn cancel_kills_the_group() {
    let tmp = tempfile::tempdir().unwrap();
    let server = "export const actions = { run(ctx) { \
                  rokan.exec(\"sh\", [\"-c\", `echo $$ > ${ctx.data_dir}/pid; exec sleep 30`]); } };";
    let (manifest, dir, data) = package(tmp.path(), server);
    let pid = data.join("pid");
    let started = Instant::now();
    let cancel = || pid.exists() && started.elapsed() > Duration::from_millis(200);
    let mut logs = Vec::new();
    let engine = Path::new(env!("CARGO_BIN_EXE_rokan-plugin"));
    let error = call::call(
        engine,
        &manifest,
        request(&manifest, &dir, &data, "actions.run"),
        &cancel,
        &mut |line| logs.push(line),
    )
    .unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    assert!(matches!(error.kind, Kind::Cancelled), "{}", error.message);
    assert_eq!(error.message, "cancelled");
    let sleep: libc::pid_t = std::fs::read_to_string(&pid).unwrap().trim().parse().unwrap();
    let gone = Instant::now() + Duration::from_secs(2);
    while unsafe { libc::kill(sleep, 0) } == 0 {
        assert!(Instant::now() < gone, "sleep ({sleep}) outlived the cancelled call");
        std::thread::sleep(Duration::from_millis(20));
    }
    let error = std::io::Error::last_os_error();
    assert_eq!(error.raw_os_error(), Some(libc::ESRCH), "kill({sleep}, 0): {error}");
}

#[test]
fn oversized_line_is_a_script_error() {
    let tmp = tempfile::tempdir().unwrap();
    let (manifest, dir, data) = package(tmp.path(), "");
    let engine = tmp.path().join("engine");
    std::fs::write(
        &engine,
        format!(
            "#!/bin/sh\nhead -c {} /dev/zero | tr '\\0' x\necho\n",
            call::MAX_LINE + 1
        ),
    )
    .unwrap();
    std::fs::set_permissions(&engine, std::fs::Permissions::from_mode(0o755)).unwrap();
    let started = Instant::now();
    let error = call::call(
        &engine,
        &manifest,
        request(&manifest, &dir, &data, "actions.run"),
        &|| false,
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(error.kind, Kind::Script), "{}", error.message);
    assert_eq!(
        error.message,
        format!("the engine sent a message longer than {} bytes", call::MAX_LINE)
    );
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
}

#[test]
fn a_child_that_never_reads_its_request_ends_at_the_limit() {
    let tmp = tempfile::tempdir().unwrap();
    let (manifest, dir, data) = package(tmp.path(), "");
    let engine = fake(tmp.path(), "exec sleep 100");
    let big = |seconds| Request {
        args: Some(json!({ "pad": "x".repeat(1 << 20) })),
        seconds,
        ..request(&manifest, &dir, &data, "actions.run")
    };
    let started = Instant::now();
    let error = call::call(&engine, &manifest, big(1), &|| false, &mut |_| {}).unwrap_err();
    assert_eq!(
        (error.kind, started.elapsed() < Duration::from_millis(4500)),
        (Kind::Timeout, true),
        "{error:?}"
    );
    let started = Instant::now();
    let cancel = || started.elapsed() > Duration::from_millis(300);
    let error = call::call(&engine, &manifest, big(30), &cancel, &mut |_| {}).unwrap_err();
    assert_eq!(
        (error.kind, started.elapsed() < Duration::from_millis(1500)),
        (Kind::Cancelled, true),
        "{error:?}"
    );
}

#[test]
fn a_listing_shares_one_deadline() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, dir, data) = package(tmp.path(), "");
    let query = |id: &str| {
        format!(
            "[[queries]]\nid = \"{id}\"\nlabel = {{ en = \"Q\" }}\ncolumns = [{{ id = \"name\", label = {{ en = \"N\" }} }}]\n"
        )
    };
    let toml = format!(
        "api = 1\nid = \"demo\"\nversion = \"1.0.0\"\nname = {{ en = \"D\" }}\nsummary = {{ en = \"D\" }}\nauthor = \"R\"\nagent = \"0.1.0\"\n\
         [[services]]\nfrom = \"a\"\n[[services]]\nfrom = \"b\"\n[[services]]\nfrom = \"c\"\n{}{}{}",
        query("a"),
        query("b"),
        query("c")
    );
    let manifest = Manifest::from_toml(&toml).unwrap();
    let engine = fake(tmp.path(), "exec sleep 100");
    let request = Request {
        args: None,
        seconds: 1,
        ..request(&manifest, &dir, &data, "services")
    };
    let started = Instant::now();
    let listed = call::call(&engine, &manifest, request, &|| false, &mut |_| {}).unwrap();
    assert!(
        started.elapsed() < Duration::from_millis(4500),
        "{:?}",
        started.elapsed()
    );
    let error = json!("did not finish within 1 s");
    assert_eq!(
        listed,
        json!([{ "from": "a", "error": error }, { "from": "b", "error": error }, { "from": "c", "error": error }])
    );
}

#[test]
fn a_panicking_log_sink_still_kills_the_helper() {
    let tmp = tempfile::tempdir().unwrap();
    let server = "export const actions = { run() { \
                  rokan.exec(\"sh\", [\"-c\", \"sleep 30 >/dev/null 2>&1 & echo $! > pid\"]); rokan.log(\"x\"); } };";
    let (manifest, dir, data) = package(tmp.path(), server);
    let request = request(&manifest, &dir, &data, "actions.run");
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        call::call(Path::new(ENGINE), &manifest, request, &|| false, &mut |_| {
            panic!("the sink failed")
        })
    }));
    assert!(unwound.is_err());
    assert_gone(
        std::fs::read_to_string(data.join("pid"))
            .unwrap()
            .trim()
            .parse()
            .unwrap(),
    );
}

#[test]
fn an_impossible_time_limit_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let (manifest, dir, data) = package(tmp.path(), "");
    let request = Request {
        seconds: u64::MAX,
        ..request(&manifest, &dir, &data, "actions.run")
    };
    let error = call::call(Path::new(ENGINE), &manifest, request, &|| false, &mut |_| {}).unwrap_err();
    assert_eq!(error.kind, Kind::Args, "{error:?}");
}

#[test]
fn a_result_stands_once_it_is_read() {
    let tmp = tempfile::tempdir().unwrap();
    let (manifest, dir, data) = package(tmp.path(), "");
    let engine = fake(
        tmp.path(),
        "printf '{\"ok\":null}\\n'\n: > \"$0.printed\"\nexec sleep 100",
    );
    let marker = tmp.path().join("engine.printed");
    let printed = std::cell::OnceCell::new();
    let cancel = || marker.exists() && printed.get_or_init(Instant::now).elapsed() > Duration::from_millis(300);
    let result = call::call(
        &engine,
        &manifest,
        request(&manifest, &dir, &data, "actions.run"),
        &cancel,
        &mut |_| {},
    );
    assert_eq!(result, Ok(Value::Null));
    let since = printed.get().map(Instant::elapsed).unwrap_or_default();
    assert!(since < Duration::from_millis(1000), "{since:?}");

    let engine = fake(tmp.path(), "sleep 1.5\nprintf '{\"ok\":null}\\n'");
    let request = Request {
        seconds: 1,
        ..request(&manifest, &dir, &data, "actions.run")
    };
    assert_eq!(
        call::call(&engine, &manifest, request, &|| false, &mut |_| {}),
        Ok(Value::Null)
    );
}

#[test]
fn engine_messages() {
    let tmp = tempfile::tempdir().unwrap();
    let (manifest, dir, data) = package(tmp.path(), "");
    let failed = |kind, message: &str| {
        Err(call::Error {
            kind,
            message: message.into(),
        })
    };
    let cases: Vec<(&str, Result<Value, call::Error>)> = vec![
        (r#"{"log":"a"}\n{"ok":null}"#, Ok(Value::Null)),
        (
            r#"{"ok":null}\n{"error":{"kind":"fail","message":"x"}}"#,
            Ok(Value::Null),
        ),
        (
            r#"{"error":{"kind":"fail","message":"x"}}\n{"ok":null}"#,
            failed(Kind::Fail, "x"),
        ),
        (
            r#"{"error":{"kind":"timeout","message":"x"}}"#,
            failed(Kind::Timeout, "x"),
        ),
        (
            r#"{"error":{"kind":"cancelled","message":"x"}}"#,
            failed(Kind::Script, "x"),
        ),
        (r#"{"error":{"kind":"args","message":"x"}}"#, failed(Kind::Script, "x")),
        (
            r#"garbage\n{"ok":null}"#,
            failed(Kind::Script, "the engine sent a malformed message"),
        ),
        (
            r#"{"missing":false}"#,
            failed(Kind::Script, "the engine sent a malformed message"),
        ),
        (
            "",
            failed(Kind::Script, "the engine exited without a result (exit code 0)"),
        ),
    ];
    for (lines, expected) in cases {
        let body = match lines {
            "" => "true".to_string(),
            _ => format!("printf '%s\\n' '{}'", lines.replace("\\n", "' '")),
        };
        let engine = fake(tmp.path(), &body);
        let got = call::call(
            &engine,
            &manifest,
            request(&manifest, &dir, &data, "actions.run"),
            &|| false,
            &mut |_| {},
        );
        assert_eq!(got, expected, "{lines}");
    }
}

#[test]
fn a_call_cancelled_before_it_starts_does_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let (manifest, dir, data) = package(tmp.path(), "");
    let engine = tmp.path().join("no-engine");
    for function in ["install", "services", "logs", "actions.run", "queries.items"] {
        let error = call::call(
            &engine,
            &manifest,
            request(&manifest, &dir, &data, function),
            &|| true,
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(error.kind, Kind::Cancelled, "{function}: {error:?}");
    }
}

#[test]
fn rokan_functions_refuse_to_start_after_the_limit() {
    let late = [
        "rokan.write(\"late\", \"x\")",
        "rokan.exec(\"touch\", [\"late\"])",
        "rokan.read(\"late\")",
        "rokan.log(\"late\")",
    ];
    std::thread::scope(|scope| {
        for call in late {
            scope.spawn(move || {
                let tmp = tempfile::tempdir().unwrap();
                let server =
                    format!("export const actions = {{ run() {{ rokan.exec(\"sleep\", [\"2\"]); {call}; }} }};");
                let (manifest, dir, data) = package(tmp.path(), &server);
                let request = Request {
                    seconds: 1,
                    ..request(&manifest, &dir, &data, "actions.run")
                };
                let mut logs = Vec::new();
                let result = call::call(Path::new(ENGINE), &manifest, request, &|| false, &mut |l| logs.push(l));
                assert!(
                    matches!(&result, Err(e) if e.kind == Kind::Timeout),
                    "{call}: {result:?}"
                );
                assert!(logs.is_empty() && !data.join("late").exists(), "{call}: {logs:?}");
            });
        }
    });
}

#[test]
fn the_engine_gets_no_stderr() {
    let tmp = tempfile::tempdir().unwrap();
    let (manifest, dir, data) = package(tmp.path(), "");
    let engine = fake(
        tmp.path(),
        "if [ /dev/fd/2 -ef /dev/null ]; then echo '{\"ok\":null}'; else echo '{\"error\":{\"kind\":\"fail\",\"message\":\"inherited\"}}'; fi",
    );
    let result = call::call(
        &engine,
        &manifest,
        request(&manifest, &dir, &data, "actions.run"),
        &|| false,
        &mut |_| {},
    );
    assert_eq!(result, Ok(Value::Null));
}

#[test]
fn cancel_ends_a_listing_between_sources() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, dir, data) = package(tmp.path(), "");
    let toml = "api = 1\nid = \"demo\"\nversion = \"1.0.0\"\nname = { en = \"D\" }\nsummary = { en = \"D\" }\n\
                author = \"R\"\nagent = \"0.1.0\"\n[[services]]\nfrom = \"a\"\n[[services]]\nfrom = \"b\"\n\
                [[queries]]\nid = \"a\"\nlabel = { en = \"Q\" }\ncolumns = [{ id = \"name\", label = { en = \"N\" } }]\n\
                [[queries]]\nid = \"b\"\nlabel = { en = \"Q\" }\ncolumns = [{ id = \"name\", label = { en = \"N\" } }]\n";
    let manifest = Manifest::from_toml(toml).unwrap();
    let engine = fake(tmp.path(), "exec sleep 100");
    let started = Instant::now();
    let cancel = || started.elapsed() > Duration::from_millis(300);
    let request = Request {
        args: None,
        ..request(&manifest, &dir, &data, "services")
    };
    let result = call::call(&engine, &manifest, request, &cancel, &mut |_| {});
    assert!(matches!(&result, Err(e) if e.kind == Kind::Cancelled), "{result:?}");
}

#[test]
fn services_of_an_official_source() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, dir, data) = package(
        tmp.path(),
        "export const queries = { a: () => [{ name: \"x.service\" }] };",
    );
    let toml = "api = 1\nid = \"demo\"\nversion = \"1.0.0\"\nname = { en = \"D\" }\nsummary = { en = \"D\" }\n\
                author = \"R\"\nagent = \"0.1.1\"\n[packages]\ndnf = [\"demo\"]\n[[services]]\nfrom = \"a\"\n\
                [[services]]\nunit = \"demo.service\"\n[[queries]]\nid = \"a\"\nlabel = { en = \"Q\" }\n\
                columns = [{ id = \"name\", label = { en = \"N\" }, chars = \"a-z.\", max = 32 }]\n\
                [[sources]]\nmanager = \"dnf\"\nurl = \"https://example.com\"\nkey = \"k\"\npackages = [\"demo\"]\n\
                take = [\"demo\"]\nservices = [\"demo-{version}.service\"]\nreleases = { 9 = [\"18\"] }\n";
    let manifest = Manifest::from_toml(toml).unwrap();
    assert_eq!(manifest.validate(), Vec::<String>::new());
    let row = json!({ "unit": "x.service", "managed": false, "available": true });
    let fixed = |unit: &str| json!({ "unit": unit, "managed": true, "available": true });
    for (source_version, expected) in [
        (None, json!([row, fixed("demo.service")])),
        (Some("18"), json!([fixed("demo-18.service"), row])),
    ] {
        let mut request = Request {
            args: None,
            ..request(&manifest, &dir, &data, "services")
        };
        request.ctx.package_manager = Some("dnf".into());
        request.ctx.source_version = source_version.map(Into::into);
        let listed = call::call(Path::new(ENGINE), &manifest, request, &|| false, &mut |_| {});
        assert_eq!(listed, Ok(expected), "{source_version:?}");
    }
}

/// `rokan-plugin __js` started by hand, in its caller's process group, with nobody reading its output: it ends
/// itself and leaves the caller's group alone.
#[test]
fn an_engine_outside_call_kills_only_itself() {
    let tmp = tempfile::tempdir().unwrap();
    let server = "export const actions = { run() { rokan.exec(\"sleep\", [\"0.5\"]); rokan.log(\"late\"); } };";
    let (manifest, dir, data) = package(tmp.path(), server);
    let input = tmp.path().join("request.json");
    std::fs::write(
        &input,
        serde_json::to_vec(&request(&manifest, &dir, &data, "actions.run")).unwrap(),
    )
    .unwrap();
    let out = std::process::Command::new("sh")
        .args(["-c", "\"$0\" __js < \"$1\" | true; echo alive", ENGINE])
        .arg(&input)
        .process_group(0)
        .output()
        .unwrap();
    assert_eq!(
        (out.status.code(), String::from_utf8_lossy(&out.stdout).as_ref()),
        (Some(0), "alive\n"),
        "{:?}",
        out.status
    );
}

#[test]
fn an_unreadable_lifecycle_script_is_an_error() {
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let (manifest, dir, data) = package(tmp.path(), "export function install() {}");
    let install = |dir: &Path| {
        let request = Request {
            dir: dir.to_path_buf(),
            args: None,
            ..request(&manifest, dir, &data, "install")
        };
        call::call(Path::new(ENGINE), &manifest, request, &|| false, &mut |_| {})
    };
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o600)).unwrap();
    let unreadable = install(&dir);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        matches!(&unreadable, Err(e) if e.kind == Kind::Script && e.message.contains("server.js")),
        "{unreadable:?}"
    );
    let missing = install(&tmp.path().join("no-package"));
    assert!(matches!(&missing, Err(e) if e.kind == Kind::Script), "{missing:?}");
    std::fs::remove_file(dir.join("server.js")).unwrap();
    assert_eq!(install(&dir), Ok(Value::Null));
}
