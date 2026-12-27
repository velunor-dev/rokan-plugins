//! One call of a `server.js` function as every host makes it (docs/server-js.md in the plugin repository): the function
//! names, the argument and option checks, `ctx`, the query result rules and the host's rules for names that queries
//! supply. With feature `runner`, the parent side: `call` starts `<engine> __js` (`child.rs`) in a new session with the
//! cleared environment, sends the request on stdin, reads the engine's messages, enforces one deadline for the whole
//! call, polls for cancellation, and on every way out sends SIGKILL to the session's process group and reaps the
//! engine; it dispatches: `update` falls back to `install`, a lifecycle function that is not exported is skipped, and
//! `services` and `logs` list those blocks as hosts show them. `stop_services` is the uninstall step that stops the
//! managed services before the function runs. Which services are managed follows `ctx.source_version`, the version
//! chosen from the plugin's official source (none: the system's own packages). A process the script moved to another
//! process group or session is not reached.
//! Memory stays bounded whatever the script does: the engine refuses a query result over `MAX_RESULT`, the parent
//! holds at most one line from the engine at a time and refuses one over `MAX_LINE`, and log entries go to the
//! caller one by one, at most `MAX_LOG_ENTRIES` per call, each cut to `MAX_STRING` bytes.
//! Preconditions: the manifest has passed `Manifest::validate`, and the `Request` comes from the host itself (its
//! function, `args` and `seconds` already checked with `check_call` and the manifest). The host must not reap
//! children it did not start (`waitpid(-1)`, `SIGCHLD` ignored) and must be built with `panic = "unwind"`: the
//! engine is killed and reaped by a guard that runs on unwinding. `call` blocks until the engine is reaped; an engine
//! stuck in uninterruptible sleep (a hung network file system) survives SIGKILL and holds the calling thread, so a
//! host that needs a hard bound runs `call` on a thread it can abandon.
//! A query result is read row by row, so many tiny rows cost no more than the text they came in.

use crate::manifest::{self, ColumnKind, Manifest, Query, QueryKind};
use serde::de::{Error as _, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The engine's first argument: hosts start the engine as `<program> __js`.
pub const ARG: &str = "__js";
pub const PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";
pub const SHORT: Duration = Duration::from_secs(30);
pub const LONG: Duration = Duration::from_secs(30 * 60);
/// How long after its time limit the engine has to report before its process group is killed.
pub const GRACE: Duration = Duration::from_secs(2);
pub const MAX_ROWS: usize = 1000;
pub const MAX_STRING: usize = 1024;
/// The largest query result, as `JSON.stringify` returns it, that the engine sends.
pub const MAX_RESULT: usize = 2 << 20;
/// The longest line the parent accepts from the engine.
pub const MAX_LINE: usize = MAX_RESULT + (64 << 10);
/// Log entries one call passes on (a `services` or `logs` listing is one call), each cut with `cut`; past the limit,
/// one last entry says the rest was dropped and the call goes on.
pub const MAX_LOG_ENTRIES: usize = 1000;
pub const LOG_DROPPED: &str = "Further log output was dropped: a call keeps at most 1000 entries.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Function {
    Prepare,
    Install,
    Update,
    Uninstall,
    Services,
    Logs,
    Query(String),
    Action(String),
}

impl Function {
    pub fn parse(name: &str) -> Result<Function, String> {
        Ok(match name.split_once('.') {
            None if name == "prepare" => Function::Prepare,
            None if name == "install" => Function::Install,
            None if name == "update" => Function::Update,
            None if name == "uninstall" => Function::Uninstall,
            None if name == "services" => Function::Services,
            None if name == "logs" => Function::Logs,
            Some(("queries", id)) => Function::Query(id.into()),
            Some(("actions", id)) => Function::Action(id.into()),
            _ => {
                return Err(format!(
                    "{name:?} is not prepare, install, update, uninstall, services, logs, queries.<id> or actions.<id>"
                ));
            }
        })
    }

    pub fn name(&self) -> String {
        match self {
            Function::Prepare => "prepare".into(),
            Function::Install => "install".into(),
            Function::Update => "update".into(),
            Function::Uninstall => "uninstall".into(),
            Function::Services => "services".into(),
            Function::Logs => "logs".into(),
            Function::Query(id) => format!("queries.{id}"),
            Function::Action(id) => format!("actions.{id}"),
        }
    }
}

/// The function exists in the manifest and its arguments are valid. Returns the arguments to pass (actions only)
/// and the time limit.
pub fn check_call(m: &Manifest, f: &Function, args: Option<&Value>) -> Result<(Option<Value>, Duration), String> {
    let (checked, limit) = match f {
        Function::Prepare | Function::Install | Function::Update | Function::Uninstall => (None, LONG),
        Function::Services | Function::Logs => (None, SHORT),
        Function::Query(id) => {
            m.query(id)
                .ok_or_else(|| format!("plugin.toml declares no query {id:?}"))?;
            (None, SHORT)
        }
        Function::Action(id) => {
            let action = m
                .action(id)
                .ok_or_else(|| format!("plugin.toml declares no action {id:?}"))?;
            let checked = check_args(m, action, args.unwrap_or(&json!({})))?;
            (Some(checked), if action.long { LONG } else { SHORT })
        }
    };
    if checked.is_none() && args.is_some() {
        return Err(format!("{} takes no arguments", f.name()));
    }
    Ok((checked, limit))
}

/// `old_version` is required for `update`, which always replaces some version, and only there; stopping the managed
/// services first is only for `uninstall`. The messages name the options of `rokan-plugin run`.
pub fn check_options(f: &Function, old_version: Option<&str>, stop_services: bool) -> Result<(), String> {
    match (f == &Function::Update, old_version) {
        (true, None) => return Err("update needs the version it replaces (--old-version)".into()),
        (false, Some(_)) => return Err("--old-version is only for update".into()),
        _ => {}
    }
    if stop_services && f != &Function::Uninstall {
        return Err("--stop-services is only for uninstall".into());
    }
    Ok(())
}

/// `ctx` as the function receives it. The fields are in name order, the order scripts see them in.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ctx {
    pub arch: String,
    pub data_dir: PathBuf,
    pub distro: Option<String>,
    pub distro_version: Option<String>,
    pub id: String,
    pub old_version: Option<String>,
    pub package_dir: PathBuf,
    pub package_manager: Option<String>,
    pub source_version: Option<String>,
    pub version: String,
}

impl Ctx {
    /// `ctx` on this host: its package manager, `ID` and `VERSION_ID` from `/etc/os-release`, its architecture.
    pub fn new(
        m: &Manifest,
        package_dir: PathBuf,
        data_dir: PathBuf,
        old_version: Option<String>,
        source_version: Option<String>,
    ) -> Ctx {
        let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
        Ctx {
            arch: std::env::consts::ARCH.into(),
            data_dir,
            distro: os_release(&release, "ID"),
            distro_version: os_release(&release, "VERSION_ID"),
            id: m.id.clone(),
            old_version,
            package_dir,
            package_manager: package_manager().map(Into::into),
            source_version,
            version: m.version.clone(),
        }
    }
}

/// What the parent sends the engine on stdin. `seconds` is the function's time limit. Not `Debug`: `args` may hold a
/// `secret` field.
#[derive(Serialize, Deserialize)]
pub struct Request {
    pub dir: PathBuf,
    pub function: String,
    pub ctx: Ctx,
    pub args: Option<Value>,
    pub seconds: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Args,
    Fail,
    Script,
    Timeout,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Error {
    pub kind: Kind,
    pub message: String,
}

/// The host's package manager, as `ctx.package_manager` reports it.
pub fn package_manager() -> Option<&'static str> {
    [
        ("apt", "/usr/bin/apt-get"),
        ("dnf", "/usr/bin/dnf"),
        ("pacman", "/usr/bin/pacman"),
    ]
    .into_iter()
    .find(|(_, program)| Path::new(program).exists())
    .map(|(name, _)| name)
}

/// A value from os-release text: unquoted, in 'single quotes', or in "double quotes" with `\"`, `\\`, `\$` and
/// `` \` `` escapes. The last assignment wins; an empty value is none.
pub fn os_release(text: &str, key: &str) -> Option<String> {
    let raw = text
        .lines()
        .filter_map(|l| l.trim().strip_prefix(key)?.strip_prefix('='))
        .next_back()?;
    let value = if let Some(inner) = raw.strip_prefix('\'').and_then(|r| r.strip_suffix('\'')) {
        inner.to_owned()
    } else if let Some(inner) = raw.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
        let mut out = String::new();
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            match (c, chars.clone().next()) {
                ('\\', Some(next @ ('"' | '\\' | '$' | '`'))) => {
                    out.push(next);
                    chars.next();
                }
                _ => out.push(c),
            }
        }
        out
    } else {
        raw.to_owned()
    };
    (!value.is_empty()).then_some(value)
}

/// The host's rule for a log file it shows: an absolute, normalised path that resolves, after symbolic links, to a
/// regular file under `/var/log/`. A host checks it again when it opens the file, and opens the resolved path.
pub fn log_available(path: &str) -> bool {
    let resolved = Path::new(path).canonicalize();
    let root = Path::new("/var/log").canonicalize();
    match (manifest::log_file(path), resolved, root) {
        (true, Ok(file), Ok(root)) => file.starts_with(&root) && file != root && file.is_file(),
        _ => false,
    }
}

/// The rule each first-column value of query `id` must also pass when `[[services]]` or `[[logs]]` take their names
/// from it: a service name, or for logs a service name or a log file; both when both use it.
pub fn names(m: &Manifest, id: &str) -> fn(&str) -> bool {
    let from = |list: &[manifest::Source]| list.iter().any(|s| s.from.as_deref() == Some(id));
    match (from(&m.services), from(&m.logs)) {
        (true, _) => manifest::unit,
        (false, true) => |name| manifest::unit(name) || manifest::log_file(name),
        (false, false) => |_| true,
    }
}

/// The host's check of a client's form values: every declared field present and valid, nothing else, and for a row
/// action the row identifier valid for the first column of its table.
pub fn check_args(manifest: &Manifest, action: &manifest::Action, args: &Value) -> Result<Value, String> {
    let given = args.as_object().ok_or("arguments must be a JSON object")?;
    for key in given.keys() {
        if key != "row" && !action.fields.iter().any(|f| &f.id == key) {
            return Err(format!("{key}: no such field"));
        }
    }
    for f in &action.fields {
        let value = given.get(&f.id).ok_or_else(|| format!("{}: missing", f.id))?;
        manifest::check_value(f, value).map_err(|m| format!("{}: {m}", f.id))?;
    }
    match (action.row, given.get("row")) {
        (true, Some(Value::String(row))) => {
            let table = action
                .on
                .as_deref()
                .and_then(|on| manifest.query(on))
                .ok_or("row: the action belongs to no table")?;
            manifest::check_row(table, row).map_err(|m| format!("row: {m}"))?;
        }
        (true, _) => return Err("row: missing".into()),
        (false, Some(_)) => return Err("row: this is not a row action".into()),
        (false, None) => {}
    }
    Ok(args.clone())
}

/// Cuts `text` longer than `MAX_STRING` bytes to its first `MAX_STRING` bytes, moved back to the start of a UTF-8
/// character, followed by `…`; whether it did. Query strings and log entries are cut this way.
pub fn cut(text: &mut String) -> bool {
    if text.len() <= MAX_STRING {
        return false;
    }
    text.truncate(text.floor_char_boundary(MAX_STRING));
    text.push('…');
    true
}

/// Query results: every row returned is checked (cell types included) before anything is cut, so a bad row past the
/// first 1000 is still an error. Cells of undeclared columns and `null` cells are dropped; rows past 1000 are dropped
/// and strings are cut to their first 1024 bytes (back to a UTF-8 boundary) followed by `…`, both marking the result
/// as truncated. A table row is checked by its identifier as returned, before any cut and against every row
/// returned: when it is missing, breaks the first column's `chars` and `max`, fails `names`, or is shared with another
/// row (even one past the first 1000), the row is kept but its zero-based index is listed in `invalid` and it gets no
/// row actions. A cut identifier ends in `…`, outside every `chars` set, so it can never pass for a valid one.
///
/// `json` is read row by row and only what the result keeps stays in memory.
pub fn rows(q: &Query, json: &str, names: fn(&str) -> bool) -> Result<Value, String> {
    if !json.trim_start().starts_with('[') {
        return Err("a query must return an array of rows".into());
    }
    let mut rows = Rows {
        q,
        names,
        count: 0,
        kept: Vec::new(),
        ids: Vec::new(),
        seen: HashMap::new(),
        truncated: false,
        refused: None,
    };
    let read = serde_json::Deserializer::from_str(json).deserialize_seq(&mut rows);
    if let Some(message) = rows.refused {
        return Err(message);
    }
    read.map_err(|_| "the query result is not valid JSON")?;
    let invalid: Vec<usize> = (0..rows.ids.len())
        .filter(|&i| rows.ids[i].as_ref().is_none_or(|id| rows.seen[id] > 1))
        .collect();
    Ok(json!({ "rows": rows.kept, "truncated": rows.truncated, "invalid": invalid }))
}

/// `rows` in progress. `ids` and `seen` hold the identifiers of the first `MAX_ROWS` rows; later rows only count
/// against them.
struct Rows<'a> {
    q: &'a Query,
    names: fn(&str) -> bool,
    count: usize,
    kept: Vec<Map<String, Value>>,
    ids: Vec<Option<String>>,
    seen: HashMap<String, usize>,
    truncated: bool,
    refused: Option<String>,
}

impl Rows<'_> {
    fn row(&mut self, row: Value) -> Result<(), String> {
        self.count += 1;
        let (q, number, keep) = (self.q, self.count, self.count <= MAX_ROWS);
        if q.kind == QueryKind::Table {
            let id = match row.get(&q.columns[0].id) {
                Some(Value::String(s)) => Some(s.clone()),
                Some(Value::Number(n)) => Some(n.to_string()),
                _ => None,
            }
            .filter(|id| manifest::check_row(q, id).is_ok() && (self.names)(id));
            if keep {
                if let Some(id) = &id {
                    *self.seen.entry(id.clone()).or_insert(0) += 1;
                }
                self.ids.push(id);
            } else if let Some(times) = id.and_then(|id| self.seen.get_mut(&id)) {
                *times += 1;
            }
        }
        let Value::Object(cells) = row else {
            return Err(format!("row {number}: not an object"));
        };
        let mut kept = Map::new();
        for (key, value) in cells {
            let Some(column) = q.columns.iter().find(|c| c.id == key) else {
                continue;
            };
            let mut value = match (column.kind, value) {
                (_, Value::Null) => continue,
                (ColumnKind::Text, Value::String(s)) => Value::String(s),
                (ColumnKind::Text, Value::Number(n)) => Value::String(n.to_string()),
                (ColumnKind::Number | ColumnKind::Bytes, v @ Value::Number(_))
                | (ColumnKind::Bool, v @ Value::Bool(_)) => v,
                (kind, _) => return Err(format!("row {number}: column {key:?} must hold a {kind:?} value")),
            };
            if keep
                && let Value::String(s) = &mut value
                && cut(s)
            {
                self.truncated = true;
            }
            kept.insert(key, value);
        }
        if keep {
            self.kept.push(kept);
        } else {
            self.truncated = true;
        }
        Ok(())
    }
}

impl<'de> Visitor<'de> for &mut Rows<'_> {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("an array of rows")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<(), A::Error> {
        while let Some(row) = list.next_element()? {
            if let Err(message) = self.row(row) {
                self.refused = Some(message);
                return Err(A::Error::custom("refused"));
            }
        }
        Ok(())
    }
}

#[cfg(feature = "runner")]
pub use runner::{call, stop_services};

#[cfg(feature = "runner")]
mod runner {
    use super::*;
    use serde_json::value::RawValue;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::process::{Child, Command, Stdio};
    use std::sync::mpsc;
    use std::thread;
    use std::time::Instant;

    const POLL: Duration = Duration::from_millis(100);

    fn error(kind: Kind, message: impl Into<String>) -> Error {
        Error {
            kind,
            message: message.into(),
        }
    }

    /// One line from the engine: any number of `{"log": text}`, then one of the others.
    #[derive(Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Message {
        Log(String),
        Ok(Box<RawValue>),
        Missing(bool),
        Error(Error),
    }

    /// What one call shares across the engine processes it starts.
    struct Run<'a> {
        engine: &'a Path,
        seconds: u64,
        deadline: Instant,
        cancel: &'a dyn Fn() -> bool,
        log: &'a mut dyn FnMut(String),
        entries: usize,
    }

    impl Run<'_> {
        fn log(&mut self, mut text: String) {
            self.entries += 1;
            if self.entries <= MAX_LOG_ENTRIES {
                cut(&mut text);
                (self.log)(text);
            } else if self.entries == MAX_LOG_ENTRIES + 1 {
                (self.log)(LOG_DROPPED.into());
            }
        }
    }

    /// The engine process: `end`, or dropping it on any way out of `execute` including a panic, sends SIGKILL to its
    /// process group and reaps it, once; nothing is signalled after the reap, when the pid may belong to another.
    struct Helper {
        child: Child,
        reaped: bool,
    }

    impl Helper {
        fn end(&mut self) -> std::io::Result<std::process::ExitStatus> {
            if !self.reaped {
                unsafe { libc::kill(-(self.child.id() as libc::pid_t), libc::SIGKILL) };
                let _ = self.child.kill();
            }
            self.reaped = true;
            self.child.wait()
        }
    }

    impl Drop for Helper {
        fn drop(&mut self) {
            let _ = self.end();
        }
    }

    /// Runs `request` with `<engine> __js`. Log entries go to `log` as they come; `cancel` is polled at least every
    /// 100 ms and ends the call (kind `cancelled`). Returns the query result after the result rules, the `services`
    /// or `logs` entries, or `null`.
    pub fn call(
        engine: &Path,
        manifest: &Manifest,
        mut request: Request,
        cancel: &dyn Fn() -> bool,
        log: &mut dyn FnMut(String),
    ) -> Result<Value, Error> {
        if cancel() {
            return Err(error(Kind::Cancelled, "cancelled"));
        }
        let deadline = Instant::now()
            .checked_add(Duration::from_secs(request.seconds))
            .and_then(|d| d.checked_add(GRACE))
            .ok_or_else(|| error(Kind::Args, "the time limit is out of range"))?;
        let mut run = Run {
            engine,
            seconds: request.seconds,
            deadline,
            cancel,
            log,
            entries: 0,
        };
        match request.function.as_str() {
            "services" => return listing(&mut run, manifest, true, request),
            "logs" => return listing(&mut run, manifest, false, request),
            _ => {}
        }
        let function = request.function.clone();
        let mut reply = execute(&mut run, &request)?;
        if reply.is_none() && function == "update" {
            request.function = "install".into();
            reply = execute(&mut run, &request)?;
        }
        match (reply, function.strip_prefix("queries.")) {
            (None, _) if !function.contains('.') => Ok(Value::Null),
            (None, _) => Err(error(Kind::Script, format!("server.js does not export {function}"))),
            (Some(value), Some(id)) => result(manifest, id, &value)
                .map(|(_, result)| result)
                .map_err(|message| error(Kind::Script, message)),
            (Some(_), None) => Ok(Value::Null),
        }
    }

    /// `systemctl disable --now` for each managed service, as hosts do on uninstall when the user chose to stop them.
    /// The first failure ends the uninstall there, like any failed lifecycle step; the services stopped so far stay
    /// stopped.
    pub fn stop_services(m: &Manifest, ctx: &Ctx, log: &mut dyn FnMut(String)) -> Result<(), Error> {
        let manager = ctx.package_manager.as_deref().unwrap_or_default();
        for unit in m.units(manager, ctx.source_version.as_deref()) {
            let out = Command::new("systemctl")
                .args(["disable", "--now", &unit])
                .env_clear()
                .env("PATH", PATH)
                .env("LC_ALL", "C")
                .output();
            let failed = match out {
                Ok(o) if o.status.success() => None,
                Ok(o) => Some(String::from_utf8_lossy(&o.stderr).trim().to_owned()),
                Err(e) => Some(format!("systemctl: {e}")),
            };
            if let Some(why) = failed {
                return Err(error(
                    Kind::Fail,
                    format!("Stopping and disabling {unit} failed: {why}"),
                ));
            }
            log(format!("Stopped and disabled {unit}."));
        }
        Ok(())
    }

    /// The `services` or `logs` block: each entry of the manifest list in order, a `from` entry expanded into its
    /// query's rows; the services an official source names for itself come first, in place of the fixed ones. Services
    /// name the unit and whether the lifecycle manages it (not those from queries); every entry says whether the host
    /// may use it. A query that fails gives one entry with its error instead; cancelling ends the whole list.
    fn listing(run: &mut Run, m: &Manifest, services: bool, request: Request) -> Result<Value, Error> {
        let manager = request.ctx.package_manager.clone().unwrap_or_default();
        let mut out = Vec::new();
        let entry = |name: Option<&str>, managed: bool, available: bool| {
            if services {
                json!({ "unit": name, "managed": managed, "available": available })
            } else {
                json!({ "source": name, "available": available })
            }
        };
        let source_version = request.ctx.source_version.as_deref();
        let replaced = services.then(|| m.source_units(&manager, source_version)).flatten();
        out.extend(replaced.iter().flatten().map(|unit| entry(Some(unit), true, true)));
        let mut query = request;
        for source in if services { &m.services } else { &m.logs } {
            if let Some(unit) = source.unit.as_ref().and_then(|u| u.get(&manager)) {
                if replaced.is_none() {
                    out.push(entry(Some(unit), true, true));
                }
            } else if let Some(file) = source.file.as_ref().and_then(|f| f.get(&manager)) {
                out.push(entry(Some(file), false, log_available(file)));
            } else if let Some(id) = &source.from {
                query.function = format!("queries.{id}");
                let result = match execute(run, &query) {
                    Ok(Some(value)) => result(m, id, &value),
                    Ok(None) => Err(format!("server.js does not export queries.{id}")),
                    Err(e) if e.kind == Kind::Cancelled => return Err(e),
                    Err(e) => Err(e.message),
                };
                match result {
                    Ok((q, result)) => {
                        let invalid = result["invalid"].as_array().cloned().unwrap_or_default();
                        for (i, row) in result["rows"].as_array().into_iter().flatten().enumerate() {
                            let name = row[&q.columns[0].id].as_str();
                            let valid = name.is_some_and(|name| {
                                !invalid.contains(&i.into())
                                    && (services || !name.starts_with('/') || log_available(name))
                            });
                            out.push(entry(name, false, valid));
                        }
                    }
                    Err(message) => out.push(json!({ "from": id, "error": message })),
                }
            }
        }
        Ok(Value::Array(out))
    }

    /// The query's declaration and its checked result.
    fn result<'m>(m: &'m Manifest, id: &str, value: &RawValue) -> Result<(&'m Query, Value), String> {
        let q = m.query(id).ok_or_else(|| format!("no query {id:?}"))?;
        Ok((q, rows(q, value.get(), names(m, id))?))
    }

    /// One engine process, within the call's deadline. `Ok(None)`: the script does not export the function.
    fn execute(run: &mut Run, request: &Request) -> Result<Option<Box<RawValue>>, Error> {
        let seconds = run.seconds;
        let timeout = || error(Kind::Timeout, format!("did not finish within {seconds} s"));
        if (run.cancel)() {
            return Err(error(Kind::Cancelled, "cancelled"));
        }
        if Instant::now() >= run.deadline {
            return Err(timeout());
        }
        let input = serde_json::to_vec(request).map_err(|e| error(Kind::Script, format!("bad request: {e}")))?;
        let data = &request.ctx.data_dir;
        let mut cmd = Command::new(run.engine);
        cmd.arg(ARG)
            .env_clear()
            .env("PATH", PATH)
            .env("LC_ALL", "C")
            .env("HOME", data)
            .env("DEBIAN_FRONTEND", "noninteractive")
            .current_dir(data)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                libc::umask(0o022);
                Ok(())
            });
        }
        let mut helper = Helper {
            child: cmd
                .spawn()
                .map_err(|e| error(Kind::Script, format!("cannot start the engine: {e}")))?,
            reaped: false,
        };
        let (Some(mut stdin), Some(stdout)) = (helper.child.stdin.take(), helper.child.stdout.take()) else {
            return Err(error(Kind::Script, "the engine has no pipes"));
        };
        let thread = |e: std::io::Error| error(Kind::Script, format!("cannot start a thread: {e}"));
        thread::Builder::new()
            .spawn(move || {
                let _ = stdin.write_all(&input);
            })
            .map_err(thread)?;
        let (tx, rx) = mpsc::sync_channel(1);
        thread::Builder::new()
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                loop {
                    let mut line = Vec::new();
                    match (&mut reader).take(MAX_LINE as u64 + 1).read_until(b'\n', &mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            if line.last() == Some(&b'\n') {
                                line.pop();
                            }
                            let long = line.len() > MAX_LINE;
                            if tx.send((!long).then_some(line)).is_err() || long {
                                break;
                            }
                        }
                    }
                }
            })
            .map_err(thread)?;
        let malformed = || error(Kind::Script, "the engine sent a malformed message");
        let reply = loop {
            if (run.cancel)() {
                return Err(error(Kind::Cancelled, "cancelled"));
            }
            let left = run.deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(timeout());
            }
            match rx.recv_timeout(left.min(POLL)) {
                Ok(Some(line)) => match serde_json::from_slice(&line).map_err(|_| malformed())? {
                    Message::Log(text) => run.log(text),
                    Message::Missing(false) => return Err(malformed()),
                    message => break Some(message),
                },
                Ok(None) => {
                    return Err(error(
                        Kind::Script,
                        format!("the engine sent a message longer than {MAX_LINE} bytes"),
                    ));
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break None,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        };
        match reply {
            Some(Message::Ok(value)) => Ok(Some(value)),
            Some(Message::Missing(_)) => Ok(None),
            Some(Message::Error(e)) if matches!(e.kind, Kind::Fail | Kind::Script | Kind::Timeout) => Err(e),
            Some(Message::Error(e)) => Err(error(Kind::Script, e.message)),
            Some(Message::Log(_)) | None => {
                drop(rx);
                let status = match helper.end() {
                    Ok(s) => match (s.code(), s.signal()) {
                        (Some(code), _) => format!("exit code {code}"),
                        (_, Some(signal)) => format!("killed by signal {signal}"),
                        _ => s.to_string(),
                    },
                    Err(e) => e.to_string(),
                };
                Err(error(
                    Kind::Script,
                    format!("the engine exited without a result ({status})"),
                ))
            }
        }
    }
}
