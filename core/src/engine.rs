//! The JavaScript environment shared by `server.js` and `ui.js` (QuickJS through rquickjs): the language's built-ins
//! (`Date`, `RegExp`, `JSON`, `Map`/`Set`, typed arrays, `Proxy`, `WeakRef`, `Promise`) and nothing else; `rokan` is
//! added for `server.js` by `child.rs`. QuickJS compiles modules through its eval machinery, so the `Eval` intrinsic
//! is loaded and the prelude below then removes `eval` (and QuickJS-NG's `queueMicrotask`, which is not part of the
//! language) and makes every function constructor throw. Scripts are ES
//! modules; static imports in `server.js` resolve to `.js` files inside the package (`ui.js` imports nothing, so a
//! client needs only that file); dynamic `import()` is refused because the loader closes once the entry module has
//! been linked. A memory limit and an interrupt handler bound each runtime.

use rquickjs::context::intrinsic::{
    Date, Eval, Json, MapSet, Promise, Proxy, RegExp, RegExpCompiler, TypedArrays, WeakRef,
};
use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::{Context, Ctx, Exception, Function, Module, Object, Runtime, Value};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Memory and time for `ui.js`, and for loading `server.js` in `check`.
pub const SMALL_MEMORY: usize = 16 << 20;
pub const SMALL_TIME: Duration = Duration::from_secs(1);

/// Memory for one `server.js` call; its time is the function's own limit.
pub const SERVER_MEMORY: usize = 128 << 20;

const PRELUDE: &str = r#"
"use strict";
delete globalThis.eval;
delete globalThis.queueMicrotask;
{
  const refuse = function Function() { throw new TypeError("code cannot be generated from strings"); };
  for (const f of [function () {}, function* () {}, async function () {}, async function* () {}]) {
    Object.defineProperty(Object.getPrototypeOf(f), "constructor", { value: refuse });
  }
  refuse.prototype = Object.getPrototypeOf(function () {});
  Object.defineProperty(globalThis, "Function", { value: refuse, writable: true, configurable: true });
}
"#;

/// What a module may import: nothing (`ui.js`), any `.js` file in the package directory (an unpacked package), or
/// only the files `pack` would put in the archive (`check` on a source directory).
pub enum Imports {
    No,
    Any,
    Only(BTreeSet<String>),
}

pub struct Engine {
    pub context: Context,
    _runtime: Runtime,
    interrupted: Rc<Cell<bool>>,
    open: Rc<Cell<bool>>,
    dir: PathBuf,
}

#[derive(Clone)]
struct Package {
    dir: PathBuf,
    open: Rc<Cell<bool>>,
    only: Option<Rc<BTreeSet<String>>>,
}

impl Resolver for Package {
    fn resolve<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        base: &str,
        name: &str,
        _: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<String> {
        if !self.open.get() {
            return Err(Exception::throw_message(
                ctx,
                &format!("cannot import {name:?}: only server.js imports, and only with static import statements"),
            ));
        }
        let path = resolve(base, name).ok_or_else(|| {
            Exception::throw_message(
                ctx,
                &format!("cannot import {name:?}: imports are relative paths to .js files inside the package"),
            )
        })?;
        match &self.only {
            Some(files) if !files.contains(&path) => Err(Exception::throw_message(
                ctx,
                &format!("cannot import {path:?}: pack leaves it out of the package"),
            )),
            _ => Ok(path),
        }
    }
}

impl Loader for Package {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        _: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<Module<'js>> {
        let source = std::fs::read(self.dir.join(name))
            .map_err(|e| Exception::throw_message(ctx, &format!("cannot import {name:?}: {e}")))?;
        Module::declare(ctx.clone(), name, source)
    }
}

/// `./x.js` and `../x.js` relative to the importing file, kept inside the package; anything else is refused.
fn resolve(base: &str, name: &str) -> Option<String> {
    if !(name.starts_with("./") || name.starts_with("../")) || !name.ends_with(".js") {
        return None;
    }
    let mut parts: Vec<&str> = base.split('/').collect();
    parts.pop();
    for part in name.split('/') {
        match part {
            "." => {}
            ".." => {
                parts.pop()?;
            }
            "" => return None,
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

impl Engine {
    pub fn new(dir: PathBuf, imports: Imports, memory: usize, time: Duration) -> rquickjs::Result<Engine> {
        let runtime = Runtime::new()?;
        runtime.set_memory_limit(memory);
        let interrupted = Rc::new(Cell::new(false));
        let flag = interrupted.clone();
        let deadline = Instant::now() + time;
        runtime.set_interrupt_handler(Some(Box::new(move || {
            let hit = Instant::now() >= deadline;
            flag.set(flag.get() || hit);
            hit
        })));
        let open = Rc::new(Cell::new(!matches!(imports, Imports::No)));
        let only = match imports {
            Imports::Only(files) => Some(Rc::new(files)),
            _ => None,
        };
        let package = Package {
            dir: dir.clone(),
            open: open.clone(),
            only,
        };
        runtime.set_loader(package.clone(), package);
        let context = Context::custom::<(
            Date,
            Eval,
            RegExpCompiler,
            RegExp,
            Json,
            Proxy,
            MapSet,
            TypedArrays,
            Promise,
            WeakRef,
        )>(&runtime)?;
        context.with(|ctx| ctx.eval::<(), _>(PRELUDE))?;
        Ok(Engine {
            context,
            _runtime: runtime,
            interrupted,
            open,
            dir,
        })
    }

    /// Whether the time limit stopped the script.
    pub fn interrupted(&self) -> bool {
        self.interrupted.get()
    }

    /// Loads and runs `file` of the package as a module and returns its exports. Afterwards no module can be loaded.
    pub fn module<'js>(&self, ctx: &Ctx<'js>, file: &str) -> rquickjs::Result<Object<'js>> {
        let source = std::fs::read(self.dir.join(file))
            .map_err(|e| Exception::throw_message(ctx, &format!("cannot read {file}: {e}")))?;
        let (module, promise) = Module::declare(ctx.clone(), file, source)?.eval()?;
        self.open.set(false);
        promise.finish::<()>()?;
        module.namespace()
    }
}

/// `name` or `group.name` among a module's exports, when it is a function: an own property of the exported object,
/// so `constructor`, `toString` and the like inherited from `Object.prototype` are not exported.
pub fn function<'js>(exports: &Object<'js>, path: &str) -> rquickjs::Result<Option<Function<'js>>> {
    let (holder, name) = match path.split_once('.') {
        Some((group, name)) => (own(exports, group)?.and_then(|v| v.as_object().cloned()), name),
        None => (Some(exports.clone()), path),
    };
    let Some(holder) = holder else { return Ok(None) };
    Ok(own(&holder, name)?.and_then(|v| v.as_function().cloned()))
}

fn own<'js>(object: &Object<'js>, name: &str) -> rquickjs::Result<Option<Value<'js>>> {
    for key in object.keys::<String>() {
        if key? == name {
            return object.get(name).map(Some);
        }
    }
    Ok(None)
}

/// An error as `file:line: message`, plus whether it came from `rokan.fail` (then the message alone).
pub fn describe(ctx: &Ctx<'_>, error: rquickjs::Error) -> (bool, String) {
    if !matches!(error, rquickjs::Error::Exception) {
        return (false, error.to_string());
    }
    let value = ctx.catch();
    let Some(object) = value.as_object() else {
        return (false, text(&value));
    };
    let name: String = object.get("name").unwrap_or_default();
    let message: String = object.get("message").unwrap_or_default();
    if name == "RokanFail" {
        return (true, message);
    }
    let stack: String = object.get("stack").unwrap_or_default();
    let message = if name.is_empty() || name == "Error" {
        message
    } else {
        format!("{name}: {message}")
    };
    match stack.lines().find_map(location) {
        Some(at) => (false, format!("{at}: {message}")),
        None => (false, message),
    }
}

/// `server.js:12` from a stack line such as `    at drop_role (server.js:12:9)`.
fn location(line: &str) -> Option<String> {
    let at = line.trim().strip_prefix("at ")?;
    let at = at.rsplit_once('(').map_or(at, |(_, inner)| inner.trim_end_matches(')'));
    let (rest, _column) = at.rsplit_once(':')?;
    let (file, row) = rest.rsplit_once(':')?;
    (file.ends_with(".js") && row.bytes().all(|b| b.is_ascii_digit())).then(|| format!("{file}:{row}"))
}

fn text(value: &Value<'_>) -> String {
    match value.as_string() {
        Some(s) => s.to_string().unwrap_or_default(),
        None => format!("a thrown {}", value.type_name()),
    }
}
