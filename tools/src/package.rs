//! What goes into `<id>-<version>.tar.gz` (docs/package.md): `plugin.json` first, then every file of the plugin
//! directory in byte order of its path, except `plugin.toml`, `README.md` and names starting with `.`. The archive
//! itself is `rokan_plugin_core::package::write`, reproducible, so the same sources always give the same SHA-256.
//! Every file is opened while collecting, so `check` reports an unreadable one as `pack` would. The archive may not be written
//! anywhere inside the plugin directory, where a later `pack` would collect it; it is written to a dot-named temporary
//! file next to the target and renamed into place, and only a temporary file this call created is ever removed.
//! `index` lists every `.tar.gz` of a directory, by id and version, for the online catalog (docs/package.md); each
//! must have the name `pack` gives it, so none can be listed twice. Signing and uploading are not its job.

use rokan_plugin_core::manifest;
use rokan_plugin_core::package::{self, Entry, MAX_BYTES, MAX_FILES};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub struct File {
    pub path: String,
    pub source: PathBuf,
    pub executable: bool,
    pub len: u64,
}

/// `<id>-<version>.tar.gz`
pub fn archive_name(id: &str, version: &str) -> String {
    format!("{id}-{version}.tar.gz")
}

/// The package files of a plugin directory, or every rule they break. `manifest` is the length of the `plugin.json`
/// that `pack` adds.
pub fn collect(dir: &Path, manifest: usize) -> Result<Vec<File>, Vec<String>> {
    let mut files = Vec::new();
    let mut errors = Vec::new();
    walk(dir, "", &mut files, &mut errors);
    files.sort_by(|a, b| a.path.cmp(&b.path));
    errors.extend(package::clashes(files.iter().map(|f| f.path.as_str())));
    let total: u64 = files.iter().map(|f| f.len).sum::<u64>() + manifest as u64;
    if files.len() + 1 > MAX_FILES {
        errors.push(format!(
            "a package holds at most {MAX_FILES} files, plugin.json included"
        ));
    }
    if total > MAX_BYTES {
        errors.push("the package files add up to more than 16 MiB".into());
    }
    if errors.is_empty() { Ok(files) } else { Err(errors) }
}

fn walk(dir: &Path, prefix: &str, files: &mut Vec<File>, errors: &mut Vec<String>) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => return errors.push(format!("{}: {e}", prefix.strip_suffix('/').unwrap_or("."))),
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                errors.push(format!("{}: {e}", prefix.strip_suffix('/').unwrap_or(".")));
                continue;
            }
        };
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            errors.push(format!("{prefix}{}: not UTF-8", name.to_string_lossy()));
            continue;
        };
        let path = format!("{prefix}{name}");
        if name.starts_with('.') || (prefix.is_empty() && ["plugin.toml", "README.md"].contains(&name)) {
            continue;
        }
        if package::check_path(&path).is_err() {
            errors.push(format!(
                "{path}: names may not contain control characters or \\, paths are at most 255 bytes"
            ));
            continue;
        }
        if prefix.is_empty() && name == "plugin.json" {
            errors.push("plugin.json: pack writes it from plugin.toml; remove it".into());
            continue;
        }
        match entry.metadata() {
            Ok(m) if m.is_dir() => walk(&entry.path(), &format!("{path}/"), files, errors),
            Ok(m) if m.is_file() => match fs::File::open(entry.path()) {
                Ok(_) => files.push(File {
                    path,
                    source: entry.path(),
                    executable: m.permissions().mode() & 0o111 != 0,
                    len: m.len(),
                }),
                Err(e) => errors.push(format!("{path}: {e}")),
            },
            Ok(_) => errors.push(format!("{path}: only regular files and directories are allowed")),
            Err(e) => errors.push(format!("{path}: {e}")),
        }
    }
}

/// Writes `<id>-<version>.tar.gz` into `out` and returns its path. The caller has run `check`.
pub fn pack(dir: &Path, out: &Path, id: &str, version: &str) -> Result<PathBuf, String> {
    let canonical = |p: &Path| p.canonicalize().map_err(|e| format!("{}: {e}", p.display()));
    if canonical(out)?.starts_with(canonical(dir)?) {
        return Err(format!(
            "{}: the archive would be written inside the plugin directory, where the next pack would include it; \
             run pack from outside it",
            out.display()
        ));
    }
    let toml = fs::read_to_string(dir.join("plugin.toml")).map_err(|e| format!("plugin.toml: {e}"))?;
    let json = manifest::canonical_json(&toml)?;
    let name = archive_name(id, version);
    let files = collect(dir, json.len()).map_err(|e| e.join("\n"))?;
    let target = out.join(&name);
    let temporary = out.join(format!(".{name}.{}", std::process::id()));
    let io = |e: std::io::Error| format!("{}: {e}", target.display());
    let mut file = fs::File::create_new(&temporary).map_err(|e| format!("{}: {e}", temporary.display()))?;
    let written = files
        .iter()
        .map(|f| {
            let data = fs::read(&f.source).map_err(|e| format!("{}: {}: {e}", target.display(), f.path))?;
            Ok(Entry {
                path: f.path.clone(),
                executable: f.executable,
                data,
            })
        })
        .collect::<Result<Vec<_>, String>>()
        .and_then(|entries| {
            file.write_all(&package::write(&json, &entries))
                .and_then(|_| file.sync_all())
                .map_err(io)
        });
    match written.and_then(|_| fs::rename(&temporary, &target).map_err(io)) {
        Ok(()) => Ok(target),
        Err(e) => {
            let _ = fs::remove_file(&temporary);
            Err(e)
        }
    }
}

pub fn index(dir: &Path, serial: u64) -> Result<Vec<u8>, String> {
    let mut packages = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let path = entry.map_err(|e| format!("{}: {e}", dir.display()))?.path();
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        if !file.ends_with(".tar.gz") {
            continue;
        }
        let data = fs::read(&path).map_err(|e| format!("{file}: {e}"))?;
        let m = package::read(&data).map_err(|e| format!("{file}: {e}"))?.manifest;
        let name = archive_name(&m.id, &m.version);
        if file != name {
            return Err(format!("{file}: holds {} {}, which belongs in {name}", m.id, m.version));
        }
        let version: Vec<u32> = m.version.split('.').flat_map(str::parse).collect();
        let sha256: String = Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect();
        let listed =
            json!({ "agent": m.agent, "id": m.id, "sha256": sha256, "size": data.len(), "version": m.version });
        packages.push((m.id, version, listed));
    }
    packages.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    let packages: Value = packages.into_iter().map(|(_, _, listed)| listed).collect();
    Ok(format!("{{\"serial\":{serial},\"packages\":{packages}}}").into_bytes())
}
