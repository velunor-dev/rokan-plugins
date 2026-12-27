//! `rokan-plugin check`: everything `pack` and the agent would refuse, plus the script checks a package cannot get
//! at run time. Scripts are loaded, never run: `server.js` gets a `rokan` object whose functions refuse to work, so
//! loading it must not call them; `ui.js` functions are called once with each form's fixed defaults, the values a
//! client without `ui.js` would show, to catch errors and wrong result types. Both load under the `ui.js` limits.

use crate::package;
use rokan_plugin_core::engine::{self, Engine, Imports};
use rokan_plugin_core::manifest::{self, FieldKind, Manifest};
use rokan_plugin_core::package::{MAX_MANIFEST, check_contents};
use rquickjs::{Ctx, Object, Value};
use serde_json::Value as Json;
use std::collections::BTreeSet;
use std::path::Path;

const STUB: &str = r#"
globalThis.rokan = Object.freeze(Object.fromEntries(["exec", "read", "write", "log", "fail"].map((name) => [name, () => {
  throw new Error(`rokan.${name} was called while server.js was loading; call it inside a function`);
}])));
"#;
const LIFECYCLE: [&str; 4] = ["prepare", "install", "update", "uninstall"];
const MAX_ICON: u64 = 32 << 10;

/// Everything wrong with the plugin in `dir`, one message each; control characters other than newlines (which TOML
/// diagnostics use) are replaced, so nothing in the plugin's files can drive the terminal.
pub fn check(dir: &Path) -> Result<Manifest, Vec<String>> {
    let shown = |e: String| {
        e.chars()
            .map(|c| if c.is_control() && c != '\n' { '\u{fffd}' } else { c })
            .collect()
    };
    findings(dir).map_err(|errors| errors.into_iter().map(shown).collect())
}

fn findings(dir: &Path) -> Result<Manifest, Vec<String>> {
    let text = std::fs::read_to_string(dir.join("plugin.toml")).map_err(|e| vec![format!("plugin.toml: {e}")])?;
    let manifest = Manifest::from_toml(&text).map_err(|e| vec![format!("plugin.toml: {e}")])?;
    let mut errors: Vec<String> = manifest
        .validate()
        .into_iter()
        .map(|e| format!("plugin.toml: {e}"))
        .collect();
    let json = match manifest::canonical_json(&text) {
        Ok(json) => json.len(),
        Err(e) => {
            errors.push(format!("plugin.toml: {e}"));
            0
        }
    };
    if json > MAX_MANIFEST {
        errors.push("plugin.toml: plugin.json would be larger than 64 KiB".into());
    }
    let files: BTreeSet<String> = match package::collect(dir, json) {
        Ok(files) => files.into_iter().map(|f| f.path).collect(),
        Err(e) => {
            errors.extend(e);
            BTreeSet::new()
        }
    };
    if errors.is_empty() {
        errors.extend(check_contents(&manifest, |path| {
            files
                .contains(path)
                .then(|| std::fs::read(dir.join(path)).ok())
                .flatten()
        }));
        server(dir, &files, &manifest, &mut errors);
        ui(dir, &files, &manifest, &mut errors);
        if files.contains("icon.svg") {
            icon(dir, &mut errors);
        }
    }
    if errors.is_empty() { Ok(manifest) } else { Err(errors) }
}

/// Runs `using` with the exports of `file`, or returns the loading error. Loading and `using` share one 1 s limit.
fn with_module<R>(
    dir: &Path,
    imports: Imports,
    file: &str,
    setup: &str,
    using: impl for<'js> FnOnce(&Ctx<'js>, Object<'js>, &Engine) -> R,
) -> Result<R, String> {
    let engine =
        Engine::new(dir.to_path_buf(), imports, engine::SMALL_MEMORY, engine::SMALL_TIME).map_err(|e| e.to_string())?;
    engine.context.with(|ctx| {
        let loaded = ctx.eval::<(), _>(setup).and_then(|_| engine.module(&ctx, file));
        match loaded {
            Ok(exports) => Ok(using(&ctx, exports, &engine)),
            Err(_) if engine.interrupted() => Err(format!("{file}: took longer than 1 s")),
            Err(e) => Err(engine::describe(&ctx, e).1),
        }
    })
}

fn exports<'js>(module: &Object<'js>) -> Vec<(String, Value<'js>)> {
    module.props::<String, Value>().flatten().collect()
}

fn server(dir: &Path, files: &BTreeSet<String>, m: &Manifest, errors: &mut Vec<String>) {
    if !files.contains("server.js") {
        if !m.queries.is_empty() || !m.actions.is_empty() {
            errors.push("server.js: missing; every query and action calls a function it exports".into());
        }
        return;
    }
    let declared = |group: &str| -> BTreeSet<String> {
        match group {
            "queries" => m.queries.iter().map(|q| q.id.clone()).collect(),
            _ => m.actions.iter().map(|a| a.id.clone()).collect(),
        }
    };
    let found = with_module(dir, Imports::Only(files.clone()), "server.js", STUB, |_, module, _| {
        let mut found = Vec::new();
        for (key, value) in exports(&module) {
            match (key.as_str(), value.as_object()) {
                (group @ ("queries" | "actions"), Some(object)) if !value.is_function() => {
                    let ids = declared(group);
                    for (name, value) in exports(object) {
                        if !ids.contains(&name) {
                            found.push(format!(
                                "server.js: {group}.{name} has no matching [[{group}]] in plugin.toml"
                            ));
                        } else if !value.is_function() {
                            found.push(format!("server.js: {group}.{name} must be a function"));
                        }
                    }
                    for id in ids {
                        if !engine::function(&module, &format!("{group}.{id}")).is_ok_and(|f| f.is_some()) {
                            found.push(format!(
                                "server.js: plugin.toml declares {group} {id:?} but {group}.{id} is not a function"
                            ));
                        }
                    }
                }
                (name, _) if LIFECYCLE.contains(&name) && value.is_function() => {}
                (name, _) => found.push(format!(
                    "server.js: unexpected export {name:?}; export prepare, install, update, uninstall, queries \
                     and actions only"
                )),
            }
        }
        for group in ["queries", "actions"] {
            if !declared(group).is_empty() && !module.contains_key(group).unwrap_or(false) {
                found.push(format!(
                    "server.js: plugin.toml declares {group} but server.js does not export {group}"
                ));
            }
        }
        found
    });
    match found {
        Ok(found) => errors.extend(found),
        Err(e) => errors.push(e),
    }
}

fn ui(dir: &Path, files: &BTreeSet<String>, m: &Manifest, errors: &mut Vec<String>) {
    let named = m.ui_functions();
    if !files.contains("ui.js") {
        for (place, property, name) in named {
            errors.push(format!(
                "ui.js: missing; plugin.toml {place}.ui.{property} names {name:?}"
            ));
        }
        return;
    }
    let found = with_module(dir, Imports::No, "ui.js", "", |ctx, module, engine| {
        let mut found = Vec::new();
        let mut defined = BTreeSet::new();
        for (key, value) in exports(&module) {
            if value.is_function() {
                defined.insert(key);
            } else {
                found.push(format!(
                    "ui.js: export {key:?} is not a function; keep helpers unexported"
                ));
            }
        }
        let used: BTreeSet<String> = named.iter().map(|(_, _, name)| name.to_string()).collect();
        for name in defined.difference(&used) {
            found.push(format!("ui.js: {name} is not named anywhere in plugin.toml"));
        }
        for (place, property, name) in &named {
            if !defined.contains(*name) {
                found.push(format!(
                    "ui.js: plugin.toml {place}.ui.{property} names {name:?}, which ui.js does not export"
                ));
            }
        }
        for action in &m.actions {
            let form: serde_json::Map<String, Json> = action
                .fields
                .iter()
                .map(|f| {
                    let value = if f.kind == FieldKind::Secret {
                        Json::from(0)
                    } else {
                        manifest::fixed_default(f)
                    };
                    (f.id.clone(), value)
                })
                .collect();
            for f in &action.fields {
                let Some(ui) = &f.ui else { continue };
                for (property, name) in [
                    ("visible", &ui.visible),
                    ("enabled", &ui.enabled),
                    ("check", &ui.check),
                    ("default", &ui.default),
                ] {
                    let Some(name) = name else { continue };
                    let Some(function) = module
                        .get::<_, Value>(name.as_str())
                        .ok()
                        .and_then(|v| v.as_function().cloned())
                    else {
                        continue;
                    };
                    let place = format!("ui.js: {name} (actions {:?}, field {:?}, {property})", action.id, f.id);
                    let result = ctx
                        .json_parse(Json::Object(form.clone()).to_string())
                        .and_then(|form| function.call::<_, Value>((form, "en")));
                    let result = match result {
                        Ok(v) => v,
                        Err(_) if engine.interrupted() => {
                            found.push(format!("{place}: took longer than 1 s"));
                            break;
                        }
                        Err(e) => {
                            found.push(format!("{place}: {}", engine::describe(ctx, e).1));
                            continue;
                        }
                    };
                    let ok = match property {
                        "visible" | "enabled" if result.is_bool() => Ok(()),
                        "visible" | "enabled" => Err("must return a boolean".to_string()),
                        "check" if result.is_undefined() || result.is_null() || result.is_string() => Ok(()),
                        "check" => Err("must return a string, or nothing".into()),
                        _ => ctx
                            .json_stringify(result)
                            .ok()
                            .flatten()
                            .and_then(|s| s.to_string().ok())
                            .and_then(|s| serde_json::from_str::<Json>(&s).ok())
                            .ok_or_else(|| "must return a value".to_string())
                            .and_then(|v| manifest::check_value(f, &v))
                            .map_err(|e| format!("returned a value the field does not accept: {e}")),
                    };
                    if let Err(e) = ok {
                        found.push(format!("{place}: {e}"));
                    }
                }
            }
        }
        found
    });
    match found {
        Ok(found) => errors.extend(found),
        Err(e) => errors.push(e),
    }
}

/// The icon is tinted by the apps, so it draws only with `currentColor`, and it may not script or load anything.
fn icon(dir: &Path, errors: &mut Vec<String>) {
    let path = dir.join("icon.svg");
    let meta = match std::fs::metadata(&path) {
        Ok(meta) => meta,
        Err(e) => return errors.push(format!("icon.svg: {e}")),
    };
    if meta.len() > MAX_ICON {
        return errors.push("icon.svg: larger than 32 KiB".into());
    }
    let Ok(svg) = std::fs::read_to_string(&path) else {
        return errors.push("icon.svg: not UTF-8".into());
    };
    if !svg.contains("<svg") {
        errors.push("icon.svg: not an SVG document".into());
    }
    for banned in [
        "<script",
        "<image",
        "<foreignObject",
        "<style",
        "style=",
        "href=",
        "url(",
    ] {
        if svg.contains(banned) {
            errors.push(format!("icon.svg: {banned} is not allowed"));
        }
    }
    for attr in ["fill=", "stroke=", "color="] {
        for (at, _) in svg.match_indices(attr) {
            let rest = &svg[at + attr.len()..];
            let Some(quote) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') else {
                continue;
            };
            let value = rest[1..].split(quote).next().unwrap_or_default();
            if value != "none" && value != "currentColor" {
                errors.push(format!("icon.svg: {attr}\"{value}\"; draw with currentColor or none"));
            }
        }
    }
}
