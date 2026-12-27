//! `rokan-plugin check <dir>`, `rokan-plugin pack <dir>`,
//! `rokan-plugin run [--data <dir>] [--old-version <version>] [--source-version <version>] [--stop-services] <dir>
//! <function> [json-args]`, `rokan-plugin manifest <dir | file.toml>` and `rokan-plugin index <dir> <serial>`.
//! `__js` is the internal engine process that `run` starts.

use rokan_plugin::{check, package, run};
use rokan_plugin_core::call;
use rokan_plugin_core::manifest::{self, Manifest};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "usage: rokan-plugin check <dir>
       rokan-plugin pack <dir>
       rokan-plugin run [--data <dir>] [--old-version <version>] [--source-version <version>] [--stop-services]
                        <dir> <function> [json-args]
       rokan-plugin manifest <dir | file.toml>
       rokan-plugin index <dir> <serial>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("check") if args.len() == 2 => match check::check(args[1].as_ref()) {
            Ok(_) => ExitCode::SUCCESS,
            Err(errors) => fail(&errors),
        },
        Some("pack") if args.len() == 2 => {
            let dir = PathBuf::from(&args[1]);
            let packed = check::check(&dir)
                .and_then(|m| package::pack(&dir, ".".as_ref(), &m.id, &m.version).map_err(|e| vec![e]));
            match packed {
                Ok(path) => {
                    println!("{}", path.display());
                    ExitCode::SUCCESS
                }
                Err(errors) => fail(&errors),
            }
        }
        Some("run") => run_command(&args[1..]),
        Some("manifest") if args.len() == 2 => print(manifest_json(args[1].as_ref())),
        Some("index") if args.len() == 3 => match args[2].parse() {
            Ok(serial) => print(package::index(args[1].as_ref(), serial).map_err(|e| vec![e])),
            Err(_) => usage(),
        },
        Some(arg) if arg == call::ARG => rokan_plugin_core::child_main(),
        _ => usage(),
    }
}

fn print(json: Result<Vec<u8>, Vec<String>>) -> ExitCode {
    let json = match json {
        Ok(json) => json,
        Err(errors) => return fail(&errors),
    };
    let mut out = std::io::stdout().lock();
    match out.write_all(&json).and_then(|_| out.flush()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(&[format!("stdout: {e}")]),
    }
}

/// `plugin.json` for `<dir>/plugin.toml` or a `.toml` file, after the manifest rules.
fn manifest_json(path: &Path) -> Result<Vec<u8>, Vec<String>> {
    let file = if path.is_dir() {
        path.join("plugin.toml")
    } else {
        path.to_path_buf()
    };
    let name = file.display();
    let text = std::fs::read_to_string(&file).map_err(|e| vec![format!("{name}: {e}")])?;
    let errors = Manifest::from_toml(&text).map_or_else(|e| vec![e], |m| m.validate());
    if !errors.is_empty() {
        return Err(errors.into_iter().map(|e| format!("{name}: {e}")).collect());
    }
    manifest::canonical_json(&text).map_err(|e| vec![format!("{name}: {e}")])
}

fn run_command(mut args: &[String]) -> ExitCode {
    let (mut data, mut old_version, mut source_version, mut stop_services) = (None, None, None, false);
    loop {
        match args {
            [flag, rest @ ..] if flag == "--stop-services" => {
                stop_services = true;
                args = rest;
            }
            [flag, value, rest @ ..] if flag == "--data" => {
                data = Some(PathBuf::from(value));
                args = rest;
            }
            [flag, value, rest @ ..] if flag == "--old-version" => {
                old_version = Some(value.clone());
                args = rest;
            }
            [flag, value, rest @ ..] if flag == "--source-version" => {
                source_version = Some(value.clone());
                args = rest;
            }
            _ => break,
        }
    }
    let (dir, function, json) = match args {
        [dir, function] => (dir, function, None),
        [dir, function, json] => match serde_json::from_str(json) {
            Ok(value) => (dir, function, Some(value)),
            Err(e) => {
                eprintln!("json-args: {e}");
                return ExitCode::from(2);
            }
        },
        _ => return usage(),
    };
    let engine = match std::env::current_exe() {
        Ok(engine) => engine,
        Err(e) => {
            eprintln!("cannot find this program's path: {e}");
            return ExitCode::FAILURE;
        }
    };
    let outcome = run::run(run::Call {
        engine,
        dir: dir.into(),
        function: function.clone(),
        args: json,
        data,
        old_version,
        source_version,
        stop_services,
    });
    println!("{}", outcome.reply);
    if outcome.reply.get("ok").is_some() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn fail(errors: &[String]) -> ExitCode {
    for e in errors {
        eprintln!("{e}");
    }
    ExitCode::FAILURE
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}
