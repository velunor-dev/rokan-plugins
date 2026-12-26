//! The process that runs one `server.js` function: `call::call` starts it as `<program> __js` with a cleared
//! environment, sends the `call::Request` as JSON on stdin and reads newline-delimited JSON back: any number of
//! `{"log": text}` and one final `{"ok": value}`, `{"missing": true}` when the script does not export the function, or
//! `{"error": {"kind": "fail" | "script" | "timeout", "message": text}}`. A query result larger than
//! `call::MAX_RESULT` as JSON is a script error, so no line it sends is longer than `call::MAX_LINE`. The result is
//! passed on as the text the engine wrote: parsed here, many tiny rows take 200 MiB outside the engine's memory limit.
//! Once the time limit has passed, the `rokan` functions refuse to start, so a script cannot begin new side effects
//! after its limit, and any error is reported as `timeout`; a result the script still returns stands.
//! `rokan.exec` children stay in this process's group, so the parent's SIGKILL to the group when the call ends also
//! reaches what they left behind in it. When the parent stops reading, this process kills its group itself, or only
//! itself when it does not lead its group (started by hand rather than by `call`). Log entries are cut with
//! `call::cut`, so no entry can make a line too long.
//! When a program exits but a process it started keeps its output pipes open, `rokan.exec` stops reading one second
//! later and returns what it has. Program output is decoded as UTF-8 with invalid sequences replaced (it is parsed and
//! shown, never written back); `rokan.read` refuses a file that is not valid UTF-8.

use crate::call::{self, MAX_RESULT, Request};
use crate::engine::{self, Engine, Imports};
use rquickjs::function::Opt;
use rquickjs::{Array, Coerced, Ctx, Exception, Function, IntoJs, Object, Value};
use serde_json::json;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::sync::{OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};

/// When the call's time limit passes.
static DEADLINE: OnceLock<Instant> = OnceLock::new();

pub fn main() -> ExitCode {
    let mut input = Vec::new();
    let request = io::stdin()
        .read_to_end(&mut input)
        .map_err(|e| e.to_string())
        .and_then(|_| serde_json::from_slice::<Request>(&input).map_err(|e| format!("bad request: {e}")));
    let reply = match request {
        Err(msg) => json!({ "error": { "kind": "script", "message": msg } }).to_string(),
        Ok(request) => match call(&request) {
            Ok(None) => json!({ "missing": true }).to_string(),
            Ok(Some(value)) => format!("{{\"ok\":{value}}}"),
            Err((kind, message)) => json!({ "error": { "kind": kind, "message": message } }).to_string(),
        },
    };
    emit(&reply);
    ExitCode::SUCCESS
}

fn emit(message: &str) {
    let mut out = io::stdout().lock();
    if writeln!(out, "{message}").and_then(|_| out.flush()).is_err() {
        unsafe {
            let own_group = libc::getpgrp() == libc::getpid();
            libc::kill(if own_group { 0 } else { libc::getpid() }, libc::SIGKILL);
        }
    }
}

/// Throws once the time limit has passed, so no new side effect starts after it.
fn in_time(ctx: &Ctx<'_>) -> rquickjs::Result<()> {
    match DEADLINE.get() {
        Some(deadline) if Instant::now() >= *deadline => Err(fail(ctx, "the time limit has passed".into())),
        _ => Ok(()),
    }
}

/// The result as JSON text, one line as `JSON.stringify` writes it. `Ok(None)`: the script (or `server.js` itself) does
/// not export the function; the caller decides what that means.
fn call(request: &Request) -> Result<Option<String>, (&'static str, String)> {
    let limit = Duration::from_secs(request.seconds);
    let deadline = *DEADLINE.get_or_init(|| Instant::now() + limit);
    let engine = Engine::new(request.dir.clone(), Imports::Any, engine::SERVER_MEMORY, limit)
        .map_err(|e| ("script", e.to_string()))?;
    engine.context.with(|ctx| {
        let result = run(&ctx, &engine, request);
        result.map_err(|e| match engine::describe(&ctx, e) {
            _ if engine.interrupted() || Instant::now() >= deadline => {
                ("timeout", format!("did not finish within {} s", request.seconds))
            }
            (true, message) => ("fail", message),
            (false, message) => ("script", message),
        })
    })
}

fn run<'js>(ctx: &Ctx<'js>, engine: &Engine, request: &Request) -> rquickjs::Result<Option<String>> {
    let present = request.dir.join("server.js").try_exists();
    if !present.map_err(|e| fail(ctx, format!("cannot read server.js: {e}")))? {
        fs::read_dir(&request.dir).map_err(|e| fail(ctx, format!("{}: {e}", request.dir.display())))?;
        return Ok(None);
    }
    install(ctx)?;
    let exports = engine.module(ctx, "server.js")?;
    let Some(function) = engine::function(&exports, &request.function)? else {
        return Ok(None);
    };
    let call_ctx = ctx.json_parse(serde_json::to_string(&request.ctx).map_err(|e| fail(ctx, e.to_string()))?)?;
    ctx.globals()
        .get::<_, Object>("Object")?
        .get::<_, Function>("freeze")?
        .call::<_, ()>((call_ctx.clone(),))?;
    let result: Value = match &request.args {
        Some(args) => function.call((call_ctx, ctx.json_parse(args.to_string())?))?,
        None => function.call((call_ctx,))?,
    };
    if result.is_promise() {
        return Err(Exception::throw_message(
            ctx,
            &format!(
                "{} returned a promise; server.js functions must not be async",
                request.function
            ),
        ));
    }
    if !request.function.starts_with("queries.") {
        return Ok(Some("null".into()));
    }
    match ctx.json_stringify(result)? {
        Some(text) => {
            let text = text.to_string()?;
            if text.len() > MAX_RESULT {
                return Err(fail(ctx, "the query result is larger than 2 MiB".into()));
            }
            Ok(Some(text))
        }
        None => Ok(Some("null".into())),
    }
}

fn fail<'js>(ctx: &Ctx<'js>, message: String) -> rquickjs::Error {
    Exception::throw_message(ctx, &message)
}

/// The global `rokan` object.
fn install(ctx: &Ctx<'_>) -> rquickjs::Result<()> {
    let rokan = Object::new(ctx.clone())?;
    rokan.set("exec", Function::new(ctx.clone(), exec)?)?;
    rokan.set("read", Function::new(ctx.clone(), read_file)?)?;
    rokan.set("write", Function::new(ctx.clone(), write_file)?)?;
    rokan.set("log", Function::new(ctx.clone(), log)?)?;
    rokan.set("fail", Function::new(ctx.clone(), fail_with)?)?;
    ctx.globals().set("rokan", rokan)?;
    ctx.eval::<(), _>("Object.freeze(rokan)")
}

fn log(ctx: Ctx<'_>, text: Coerced<String>) -> rquickjs::Result<()> {
    in_time(&ctx)?;
    let mut text: String = text.0.chars().filter(|c| *c == '\n' || !c.is_control()).collect();
    call::cut(&mut text);
    emit(&json!({ "log": text }).to_string());
    Ok(())
}

fn read_file<'js>(ctx: Ctx<'js>, path: String) -> rquickjs::Result<Value<'js>> {
    in_time(&ctx)?;
    match fs::read(&path) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) => text.into_js(&ctx),
            Err(e) => Err(fail(
                &ctx,
                format!(
                    "rokan.read: {path}: not valid UTF-8 (invalid byte at offset {})",
                    e.utf8_error().valid_up_to()
                ),
            )),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Value::new_null(ctx)),
        Err(e) => Err(fail(&ctx, format!("rokan.read: {path}: {e}"))),
    }
}

/// Throws an `Error` named `RokanFail`, which the engine reports as kind `fail`.
fn fail_with<'js>(ctx: Ctx<'js>, message: Coerced<String>) -> rquickjs::Result<()> {
    let error = Exception::from_message(ctx.clone(), &message.0)?;
    error.as_object().set("name", "RokanFail")?;
    Err(ctx.throw(error.into_value()))
}

fn exec<'js>(
    ctx: Ctx<'js>,
    program: String,
    args: Opt<Array<'js>>,
    opts: Opt<Object<'js>>,
) -> rquickjs::Result<Object<'js>> {
    in_time(&ctx)?;
    let parsed = (|| {
        let mut argv = Vec::new();
        for arg in args.0.iter().flat_map(|a| a.iter::<Value>()) {
            let arg = arg.map_err(|e| e.to_string())?;
            let Some(arg) = arg.as_string() else {
                return Err("arguments must be strings".to_string());
            };
            argv.push(OsString::from(arg.to_string().map_err(|e| e.to_string())?));
        }
        let mut exec = Exec {
            stdin: None,
            timeout: None,
            user: None,
        };
        for prop in opts.0.iter().flat_map(|o| o.props::<String, Value>()) {
            let (key, value) = prop.map_err(|e| e.to_string())?;
            let text = value.as_string().and_then(|s| s.to_string().ok());
            match (key.as_str(), text, value.as_number()) {
                ("stdin", Some(text), _) => exec.stdin = Some(text.into_bytes()),
                ("user", Some(text), _) => exec.user = Some(text),
                ("timeout", _, Some(n)) if n > 0.0 => {
                    exec.timeout = Some(Duration::try_from_secs_f64(n).map_err(|e| e.to_string())?)
                }
                _ => return Err(format!("bad option {key:?}")),
            }
        }
        Ok((exec, argv))
    })();
    let (code, stdout, stderr) = parsed
        .and_then(|(exec, argv)| exec.run(&program, argv))
        .map_err(|e| fail(&ctx, format!("rokan.exec: {e}")))?;
    let result = Object::new(ctx.clone())?;
    result.set("code", code)?;
    result.set("stdout", String::from_utf8_lossy(&stdout).into_owned())?;
    result.set("stderr", String::from_utf8_lossy(&stderr).into_owned())?;
    Ok(result)
}

fn write_file<'js>(ctx: Ctx<'js>, path: String, text: String, opts: Opt<Object<'js>>) -> rquickjs::Result<()> {
    in_time(&ctx)?;
    let result = (|| {
        let mut attrs = Attrs {
            mode: None,
            uid: None,
            gid: None,
        };
        for prop in opts.0.iter().flat_map(|o| o.props::<String, Value>()) {
            let (key, value) = prop.map_err(|e| e.to_string())?;
            let Some(value) = value.as_string().and_then(|s| s.to_string().ok()) else {
                return Err(format!("option {key:?} must be a string"));
            };
            match key.as_str() {
                "mode" => attrs.mode = Some(mode(&value)?),
                "owner" => attrs.uid = Some(user_id(&value)?.0),
                "group" => attrs.gid = Some(group_id(&value)?),
                _ => return Err(format!("bad option {key:?}")),
            }
        }
        write(Path::new(&path), text.as_bytes(), attrs).map_err(|e| format!("{path}: {e}"))
    })();
    result.map_err(|e| fail(&ctx, format!("rokan.write: {e}")))
}

struct Exec {
    stdin: Option<Vec<u8>>,
    timeout: Option<Duration>,
    user: Option<String>,
}

impl Exec {
    fn run(self, program: &str, args: Vec<OsString>) -> Result<(i32, Vec<u8>, Vec<u8>), String> {
        let mut cmd = Command::new(program);
        cmd.args(args)
            .stdin(if self.stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(name) = &self.user {
            switch_user(&mut cmd, name)?;
        }
        let mut child = cmd.spawn().map_err(|e| format!("cannot run {program:?}: {e}"))?;
        if let (Some(data), Some(mut pipe)) = (self.stdin, child.stdin.take()) {
            thread::spawn(move || {
                let _ = pipe.write_all(&data);
            });
        }
        let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
            return Err("no output pipes".into());
        };
        let (stdout, stderr) = (drain(stdout), drain(stderr));
        let deadline = self.timeout.map(|t| Instant::now() + t);
        let status = loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                break Some(status);
            }
            if deadline.is_some_and(|d| Instant::now() >= d) {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            thread::sleep(Duration::from_millis(10));
        };
        let grace = Instant::now() + Duration::from_secs(1);
        let (stdout, stderr) = (collect(stdout, grace), collect(stderr, grace));
        match status {
            None => Err(format!(
                "{program:?} did not finish within {} s",
                self.timeout.unwrap_or_default().as_secs_f64()
            )),
            Some(s) => Ok((
                s.code().unwrap_or_else(|| 128 + s.signal().unwrap_or(0)),
                stdout,
                stderr,
            )),
        }
    }
}

fn drain(mut pipe: impl Read + Send + 'static) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut buf = vec![0; 65536];
        while let Ok(n @ 1..) = pipe.read(&mut buf) {
            if tx.send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    rx
}

fn collect(rx: mpsc::Receiver<Vec<u8>>, until: Instant) -> Vec<u8> {
    let mut out = Vec::new();
    while let Ok(chunk) = rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
        out.extend(chunk);
    }
    out
}

#[cfg(target_os = "linux")]
fn switch_user(cmd: &mut Command, name: &str) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let (uid, gid, home) = user_id(name).and_then(|(uid, gid)| Ok((uid, gid, home_of(name)?)))?;
    let cname = std::ffi::CString::new(name).map_err(|e| e.to_string())?;
    let mut groups = vec![0 as libc::gid_t; 64];
    loop {
        let mut n = groups.len() as libc::c_int;
        if unsafe { libc::getgrouplist(cname.as_ptr(), gid, groups.as_mut_ptr(), &mut n) } >= 0 {
            groups.truncate(n as usize);
            break;
        }
        groups.resize(n as usize * 2, 0);
    }
    cmd.env("HOME", home).current_dir("/");
    unsafe {
        cmd.pre_exec(move || {
            if libc::setgroups(groups.len(), groups.as_ptr()) != 0 || libc::setgid(gid) != 0 || libc::setuid(uid) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn switch_user(_: &mut Command, _: &str) -> Result<(), String> {
    Err("the user option is only available on Linux".into())
}

fn passwd<T>(name: &str, pick: impl Fn(&libc::passwd) -> T) -> Result<T, String> {
    let cname = std::ffi::CString::new(name).map_err(|e| e.to_string())?;
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut buf = vec![0 as libc::c_char; 16384];
    let mut found = std::ptr::null_mut();
    unsafe { libc::getpwnam_r(cname.as_ptr(), &mut pwd, buf.as_mut_ptr(), buf.len(), &mut found) };
    if found.is_null() {
        return Err(format!("no user {name:?}"));
    }
    Ok(pick(&pwd))
}

fn user_id(name: &str) -> Result<(u32, u32), String> {
    passwd(name, |p| (p.pw_uid, p.pw_gid))
}

#[cfg(target_os = "linux")]
fn home_of(name: &str) -> Result<std::path::PathBuf, String> {
    passwd(name, |p| {
        std::path::PathBuf::from(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(
            unsafe { std::ffi::CStr::from_ptr(p.pw_dir) }.to_bytes(),
        ))
    })
}

fn group_id(name: &str) -> Result<u32, String> {
    let cname = std::ffi::CString::new(name).map_err(|e| e.to_string())?;
    let mut grp: libc::group = unsafe { std::mem::zeroed() };
    let mut buf = vec![0 as libc::c_char; 16384];
    let mut found = std::ptr::null_mut();
    unsafe { libc::getgrnam_r(cname.as_ptr(), &mut grp, buf.as_mut_ptr(), buf.len(), &mut found) };
    if found.is_null() {
        return Err(format!("no group {name:?}"));
    }
    Ok(grp.gr_gid)
}

fn mode(text: &str) -> Result<u32, String> {
    let digits = (3..=4).contains(&text.len()) && text.bytes().all(|b| (b'0'..=b'7').contains(&b));
    match u32::from_str_radix(text, 8) {
        Ok(m) if digits => Ok(m),
        _ => Err(format!("mode {text:?} is not an octal mode such as \"0640\"")),
    }
}

struct Attrs {
    mode: Option<u32>,
    uid: Option<u32>,
    gid: Option<u32>,
}

/// Atomic replace: a temporary file in the same directory, written, synced and renamed over the target. An existing
/// file's mode, owner and group carry over unless the options say otherwise.
fn write(path: &Path, data: &[u8], attrs: Attrs) -> io::Result<()> {
    let existing = match fs::symlink_metadata(path) {
        Ok(m) if !m.is_file() => return Err(io::Error::other("exists and is not a regular file")),
        Ok(m) => Some(m),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let mode = attrs
        .mode
        .or(existing.as_ref().map(|m| m.mode() & 0o7777))
        .unwrap_or(0o644);
    let uid = attrs.uid.or(existing.as_ref().map(|m| m.uid()));
    let gid = attrs.gid.or(existing.as_ref().map(|m| m.gid()));
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = path.file_name().ok_or_else(|| io::Error::other("has no file name"))?;
    let tmp = dir.join(format!(".{}.rokan-{}", name.to_string_lossy(), std::process::id()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    let result = (|| {
        file.write_all(data)?;
        std::os::unix::fs::fchown(&file, uid, gid)?;
        file.set_permissions(fs::Permissions::from_mode(mode))?;
        file.sync_all()?;
        fs::rename(&tmp, path)?;
        fs::File::open(dir)?.sync_all()
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}
