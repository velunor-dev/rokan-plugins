//! Hosts run calls in parallel, so the largest result made of the smallest rows must cost little more than its text
//! in each of them, and the engine must hand it on without building it again. Alone in its test binary on purpose,
//! like `bomb.rs`: the measurements are peak resident sizes.

use rokan_plugin_core::call::{self, Ctx, Request};
use rokan_plugin_core::manifest::Manifest;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// The peak resident size in MiB of this process (`RUSAGE_SELF`) or its largest child (`RUSAGE_CHILDREN`).
fn peak_rss(who: libc::c_int) -> u64 {
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    assert_eq!(unsafe { libc::getrusage(who, &mut usage) }, 0, "getrusage failed");
    // Bytes on macOS, KiB on Linux.
    (usage.ru_maxrss as u64 * if cfg!(target_os = "linux") { 1024 } else { 1 }) >> 20
}

#[test]
fn many_tiny_rows_in_parallel_stay_small() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/api/package");
    let manifest = Manifest::from_json(&std::fs::read(dir.join("plugin.json")).unwrap()).unwrap();
    let rows = "{},".repeat(call::MAX_RESULT / 3 - 1);
    std::fs::write(tmp.path().join("reply"), format!("{{\"ok\":[{rows}{{}}]}}\n")).unwrap();
    let engine = tmp.path().join("engine");
    let reply = tmp.path().join("reply");
    std::fs::write(&engine, format!("#!/bin/sh\nexec cat '{}'\n", reply.display())).unwrap();
    std::fs::set_permissions(&engine, std::fs::Permissions::from_mode(0o755)).unwrap();
    let query = || {
        let request = Request {
            dir: dir.clone(),
            function: format!("queries.{}", manifest.queries[0].id),
            ctx: Ctx::new(&manifest, dir.clone(), tmp.path().into(), None, None),
            args: None,
            seconds: 30,
        };
        let result = call::call(&engine, &manifest, request, &|| false, &mut |_| {}).unwrap();
        assert_eq!(result["rows"].as_array().unwrap().len(), call::MAX_ROWS);
    };
    let before = peak_rss(libc::RUSAGE_SELF);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(query);
        }
    });
    let grown = peak_rss(libc::RUSAGE_SELF) - before;
    assert!(grown < 128, "eight calls in parallel grew the process by {grown} MiB");
}

#[test]
fn the_engine_hands_on_many_tiny_rows_as_text() {
    let api = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/api/package");
    let manifest = Manifest::from_json(&std::fs::read(api.join("plugin.json")).unwrap()).unwrap();
    let id = &manifest.queries[0].id;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    std::fs::copy(api.join("plugin.json"), dir.join("plugin.json")).unwrap();
    let rows = call::MAX_RESULT / 3 - 1;
    let script = format!("const row = {{}};\nexport const queries = {{ {id}: () => new Array({rows}).fill(row) }};\n");
    std::fs::write(dir.join("server.js"), script).unwrap();
    let request = Request {
        dir: dir.clone(),
        function: format!("queries.{id}"),
        ctx: Ctx::new(&manifest, dir.clone(), dir.clone(), None, None),
        args: None,
        seconds: 30,
    };
    let engine = Path::new(env!("CARGO_BIN_EXE_rokan-plugin"));
    let result = call::call(engine, &manifest, request, &|| false, &mut |_| {}).unwrap();
    assert_eq!(result["rows"].as_array().unwrap().len(), call::MAX_ROWS);
    let peak = peak_rss(libc::RUSAGE_CHILDREN);
    assert!(peak < 48, "the engine peaked at {peak} MiB");
}
