//! `rokan-plugin run`: calls one `server.js` function the way the agent does (docs/server-js.md), through the same
//! checks and `call::call` from `rokan-plugin-core`, with `rokan-plugin __js` as the engine. This side loads the
//! manifest of `<dir>`, a source directory (`plugin.toml`) or an unpacked package (`plugin.json`), makes the data
//! directory and prints log entries to stderr as they come. `services` and `logs` list what the agent would show in
//! those blocks (docs/manifest.md); `uninstall` stops and disables the managed services first only when asked to.
//! shortcut: the function runs from the given directory rather than a root-owned copy, and without the agent's locks
//! and state file; enough to exercise a plugin, not a model of installation.

use rokan_plugin_core::call::{self, Ctx, Function, Request};
use rokan_plugin_core::manifest::Manifest;
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub struct Call {
    /// The `rokan-plugin` binary, started as `rokan-plugin __js`.
    pub engine: PathBuf,
    pub dir: PathBuf,
    pub function: String,
    pub args: Option<Value>,
    pub data: Option<PathBuf>,
    pub old_version: Option<String>,
    pub source_version: Option<String>,
    /// For `uninstall`: stop and disable the managed services (`[[services]] unit`) before the function runs.
    pub stop_services: bool,
}

pub struct Outcome {
    pub logs: Vec<String>,
    pub reply: Value,
}

/// Runs the call; `reply` is `{"ok": ...}` or `{"error": {"kind", "message"}}`. Logs also go to stderr as they come.
pub fn run(call: Call) -> Outcome {
    let mut logs = Vec::new();
    let result = match prepare(&call) {
        Err(message) => Err(call::Error {
            kind: call::Kind::Args,
            message,
        }),
        Ok((manifest, request)) => {
            let mut log = |line: String| {
                eprintln!("{line}");
                logs.push(line);
            };
            let stopped = if call.stop_services {
                call::stop_services(&manifest, &request.ctx, &mut log)
            } else {
                Ok(())
            };
            stopped.and_then(|()| call::call(&call.engine, &manifest, request, &|| false, &mut log))
        }
    };
    let reply = match result {
        Ok(value) => json!({ "ok": value }),
        Err(error) => json!({ "error": error }),
    };
    Outcome { logs, reply }
}

fn prepare(call: &Call) -> Result<(Manifest, Request), String> {
    let dir = call
        .dir
        .canonicalize()
        .map_err(|e| format!("{}: {e}", call.dir.display()))?;
    let manifest = match std::fs::read(dir.join("plugin.json")) {
        Ok(json) => Manifest::from_json(&json)?,
        Err(_) => {
            let text = std::fs::read_to_string(dir.join("plugin.toml")).map_err(|e| format!("plugin.toml: {e}"))?;
            Manifest::from_toml(&text)?
        }
    };
    let errors = manifest.validate();
    if !errors.is_empty() {
        return Err(format!("plugin.toml: {}", errors.join("; ")));
    }
    let function = Function::parse(&call.function)?;
    let (args, limit) = call::check_call(&manifest, &function, call.args.as_ref())?;
    call::check_options(&function, call.old_version.as_deref(), call.stop_services)?;
    if call.source_version.is_some() && manifest.sources.is_empty() {
        return Err("--source-version is only for a plugin with [[sources]]".into());
    }
    let data = call
        .data
        .clone()
        .unwrap_or_else(|| Path::new("/var/lib/rokan-plugin").join(&manifest.id));
    std::fs::create_dir_all(&data)
        .and_then(|_| std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700)))
        .map_err(|e| format!("{}: {e}", data.display()))?;
    let data = data.canonicalize().map_err(|e| e.to_string())?;
    let request = Request {
        ctx: Ctx::new(
            &manifest,
            dir.clone(),
            data,
            call.old_version.clone(),
            call.source_version.clone(),
        ),
        dir,
        function: function.name(),
        args,
        seconds: limit.as_secs(),
    };
    Ok((manifest, request))
}
