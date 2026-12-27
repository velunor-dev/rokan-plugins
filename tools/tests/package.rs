//! `pack`: reproducible archives with the right contents, and the package file rules. `read`: the archive reader the
//! agent and the apps use, against packed plugins and hand-built hostile archives. The `tar` and `flate2` crates
//! serve as an independent reader and writer here.

use rokan_plugin::{package, run};
use rokan_plugin_core::manifest;
use rokan_plugin_core::package::{self as archive, Entry};
use std::io::{Read, Write};
use std::path::Path;
use std::process::Command;

const REDIS_FILES: [&str; 6] = [
    "plugin.json",
    "icon.svg",
    "redis-deb.asc",
    "redis-rpm.asc",
    "server.js",
    "ui.js",
];

fn redis() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins/redis")
}

fn entries(archive: &Path) -> Vec<(String, u32, u64, Vec<u8>)> {
    let gz = flate2::read::GzDecoder::new(std::fs::File::open(archive).unwrap());
    let mut tar = tar::Archive::new(gz);
    tar.entries()
        .unwrap()
        .map(|e| {
            let mut e = e.unwrap();
            let h = e.header().clone();
            let mut data = Vec::new();
            e.read_to_end(&mut data).unwrap();
            (
                e.path().unwrap().to_string_lossy().into_owned(),
                h.mode().unwrap(),
                h.mtime().unwrap(),
                data,
            )
        })
        .collect()
}

#[test]
fn pack_is_reproducible_and_holds_the_package_files() {
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let first = package::pack(&redis(), a.path(), "redis", "1.0.0").unwrap();
    let second = package::pack(&redis(), b.path(), "redis", "1.0.0").unwrap();
    assert_eq!(first.file_name().unwrap(), "redis-1.0.0.tar.gz");
    assert_eq!(std::fs::read(&first).unwrap(), std::fs::read(&second).unwrap());

    let got = entries(&first);
    let names: Vec<_> = got.iter().map(|e| e.0.as_str()).collect();
    assert_eq!(names, REDIS_FILES);
    assert!(got.iter().all(|e| e.1 == 0o644 && e.2 == 0));
    let toml = std::fs::read_to_string(redis().join("plugin.toml")).unwrap();
    assert_eq!(got[0].3, manifest::canonical_json(&toml).unwrap());
}

#[test]
fn package_file_rules() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    std::fs::write(d.join("plugin.toml"), "").unwrap();
    std::fs::write(d.join("README.md"), "").unwrap();
    std::fs::write(d.join(".DS_Store"), "").unwrap();
    std::fs::create_dir(d.join("lib")).unwrap();
    std::fs::write(d.join("lib/a.js"), "").unwrap();
    std::fs::write(d.join("run.sh"), "").unwrap();
    std::fs::set_permissions(d.join("run.sh"), std::os::unix::fs::PermissionsExt::from_mode(0o750)).unwrap();
    let files = package::collect(d, 0).unwrap();
    let got: Vec<_> = files.iter().map(|f| (f.path.as_str(), f.executable)).collect();
    assert_eq!(got, [("lib/a.js", false), ("run.sh", true)]);

    let named = tempfile::tempdir().unwrap();
    std::fs::write(named.path().join("a\\b"), "").unwrap();
    assert_eq!(
        package::collect(named.path(), 0).err().unwrap(),
        ["a\\b: names may not contain control characters or \\, paths are at most 255 bytes"]
    );

    let long = tempfile::tempdir().unwrap();
    std::fs::create_dir(long.path().join("a".repeat(200))).unwrap();
    std::fs::write(long.path().join(format!("{}/{}", "a".repeat(200), "b".repeat(54))), "").unwrap();
    assert!(package::collect(long.path(), 0).is_ok());
    std::fs::write(long.path().join(format!("{}/{}", "a".repeat(200), "b".repeat(55))), "").unwrap();
    assert_eq!(
        package::collect(long.path(), 0).err().unwrap(),
        [format!(
            "{}/{}: names may not contain control characters or \\, paths are at most 255 bytes",
            "a".repeat(200),
            "b".repeat(55)
        )]
    );

    std::os::unix::fs::symlink("/etc/passwd", d.join("link")).unwrap();
    let case_sensitive = !d.join("LIB").exists();
    if case_sensitive {
        std::fs::write(d.join("Lib"), "").unwrap();
    }
    let errors = package::collect(d, 0).err().unwrap();
    assert!(
        errors
            .iter()
            .any(|e| e == "link: only regular files and directories are allowed"),
        "{errors:?}"
    );
    assert_eq!(
        errors
            .iter()
            .any(|e| e == "lib: another path differs from it only in case"),
        case_sensitive,
        "{errors:?}"
    );

    let many = tempfile::tempdir().unwrap();
    for i in 0..512 {
        std::fs::write(many.path().join(format!("f{i}")), "").unwrap();
    }
    let errors = package::collect(many.path(), 0).err().unwrap();
    assert!(errors.iter().any(|e| e.contains("at most 512 files")), "{errors:?}");
}

const MANIFEST: &str = r#"
api = 1
id = "demo"
version = "1.0.0"
name = { en = "Demo" }
summary = { en = "A demo" }
author = "Rokan"
agent = "0.1.0"

[packages]
apt = ["demo"]
"#;

#[test]
fn modules_load_from_the_packed_archive() {
    let src = tempfile::tempdir().unwrap();
    std::fs::write(src.path().join("plugin.toml"), MANIFEST).unwrap();
    std::fs::create_dir(src.path().join("lib")).unwrap();
    std::fs::write(src.path().join("lib/helper.js"), "export const word = \"packed\";\n").unwrap();
    std::fs::write(
        src.path().join("server.js"),
        "import { word } from \"./lib/helper.js\";\nexport function install() { rokan.log(word); }\n",
    )
    .unwrap();
    assert_eq!(rokan_plugin::check::check(src.path()).err(), None);
    let out = tempfile::tempdir().unwrap();
    let archive = package::pack(src.path(), out.path(), "demo", "1.0.0").unwrap();
    let unpacked = out.path().join("unpacked");
    tar::Archive::new(flate2::read::GzDecoder::new(std::fs::File::open(&archive).unwrap()))
        .unpack(&unpacked)
        .unwrap();
    let outcome = run::run(run::Call {
        engine: env!("CARGO_BIN_EXE_rokan-plugin").into(),
        dir: unpacked,
        function: "install".into(),
        args: None,
        data: Some(out.path().join("data")),
        old_version: None,
        source_version: None,
        stop_services: false,
    });
    assert_eq!(outcome.reply, serde_json::json!({ "ok": null }));
    assert_eq!(outcome.logs, ["packed"]);
}

#[test]
fn pack_refuses_an_output_inside_the_plugin_directory() {
    let src = tempfile::tempdir().unwrap();
    std::fs::write(src.path().join("plugin.toml"), MANIFEST).unwrap();
    std::fs::write(src.path().join("server.js"), "export function install() {}\n").unwrap();
    std::fs::create_dir(src.path().join("dist")).unwrap();
    for out in [
        src.path().to_path_buf(),
        src.path().join("dist"),
        src.path().join("dist/.."),
    ] {
        let err = package::pack(src.path(), &out, "demo", "1.0.0").unwrap_err();
        assert!(err.contains("inside the plugin directory"), "{err}");
    }
    let mut left: Vec<_> = walk_names(src.path());
    left.sort();
    assert_eq!(left, ["dist", "plugin.toml", "server.js"]);
}

fn walk_names(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect()
}

#[test]
fn pack_never_removes_a_file_it_did_not_create() {
    let src = tempfile::tempdir().unwrap();
    std::fs::write(src.path().join("plugin.toml"), MANIFEST).unwrap();
    std::fs::write(src.path().join("server.js"), "export function install() {}\n").unwrap();
    let out = tempfile::tempdir().unwrap();
    let theirs = out.path().join(format!(".demo-1.0.0.tar.gz.{}", std::process::id()));
    std::fs::write(&theirs, "not ours").unwrap();
    std::fs::write(out.path().join("demo-1.0.0.tar.gz"), "old").unwrap();
    assert!(package::pack(src.path(), out.path(), "demo", "1.0.0").is_err());
    assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "not ours");
    assert_eq!(
        std::fs::read_to_string(out.path().join("demo-1.0.0.tar.gz")).unwrap(),
        "old"
    );

    std::fs::remove_file(&theirs).unwrap();
    std::fs::remove_file(out.path().join("demo-1.0.0.tar.gz")).unwrap();
    std::fs::create_dir(out.path().join("demo-1.0.0.tar.gz")).unwrap();
    std::fs::write(out.path().join("demo-1.0.0.tar.gz/keep"), "kept").unwrap();
    assert!(package::pack(src.path(), out.path(), "demo", "1.0.0").is_err());
    assert_eq!(walk_names(out.path()), ["demo-1.0.0.tar.gz"]);
    assert_eq!(
        std::fs::read_to_string(out.path().join("demo-1.0.0.tar.gz/keep")).unwrap(),
        "kept"
    );
}

#[test]
fn size_limit_counts_the_real_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let json = 100;
    let big = std::fs::File::create(dir.path().join("big.bin")).unwrap();
    big.set_len(archive::MAX_BYTES - json as u64).unwrap();
    assert!(package::collect(dir.path(), json).is_ok());
    big.set_len(archive::MAX_BYTES - json as u64 + 1).unwrap();
    let errors = package::collect(dir.path(), json).err().unwrap();
    assert!(errors.iter().any(|e| e.contains("more than 16 MiB")), "{errors:?}");
}

#[test]
fn a_source_file_may_not_clash_with_the_generated_manifest() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Plugin.json"), "{}").unwrap();
    let errors = package::collect(dir.path(), 0).err().unwrap();
    assert!(
        errors
            .iter()
            .any(|e| e == "Plugin.json: another path differs from it only in case"),
        "{errors:?}"
    );
}

#[test]
fn unreadable_directories_stop_the_package() {
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("lib")).unwrap();
    std::fs::write(dir.path().join("lib/a.js"), "").unwrap();
    std::fs::set_permissions(
        dir.path().join("lib"),
        std::os::unix::fs::PermissionsExt::from_mode(0o000),
    )
    .unwrap();
    let result = package::collect(dir.path(), 0);
    std::fs::set_permissions(
        dir.path().join("lib"),
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    let errors = result.err().unwrap();
    assert!(errors.iter().any(|e| e.starts_with("lib: ")), "{errors:?}");
}

#[test]
fn unreadable_files_stop_the_package() {
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("data.txt"), "x").unwrap();
    std::fs::set_permissions(
        dir.path().join("data.txt"),
        std::os::unix::fs::PermissionsExt::from_mode(0o000),
    )
    .unwrap();
    let errors = package::collect(dir.path(), 0).err().unwrap();
    assert!(errors.iter().any(|e| e.starts_with("data.txt: ")), "{errors:?}");
}

#[test]
fn read_round_trips_write() {
    let tmp = tempfile::tempdir().unwrap();
    let packed = package::pack(&redis(), tmp.path(), "redis", "1.0.0").unwrap();
    let got = archive::read(&std::fs::read(packed).unwrap()).unwrap();
    let json = manifest::canonical_json(&std::fs::read_to_string(redis().join("plugin.toml")).unwrap()).unwrap();
    assert_eq!(got.manifest.id, "redis");
    assert_eq!(got.manifest_json, json);
    let sources: Vec<Entry> = package::collect(&redis(), json.len())
        .unwrap()
        .into_iter()
        .map(|f| Entry {
            data: std::fs::read(&f.source).unwrap(),
            path: f.path,
            executable: f.executable,
        })
        .collect();
    assert_eq!(got.files, sources);

    let json = manifest::canonical_json(MANIFEST).unwrap();
    let files = [
        Entry {
            path: format!("{}/{}.js", "d".repeat(120), "f".repeat(120)),
            executable: false,
            data: b"export const x = 1;\n".to_vec(),
        },
        Entry {
            path: "bin/run.sh".into(),
            executable: true,
            data: vec![0; 1000],
        },
        Entry {
            path: "empty".into(),
            executable: false,
            data: Vec::new(),
        },
    ];
    let back = archive::read(&archive::write(&json, &files)).unwrap();
    assert_eq!(back.manifest_json, json);
    let mut sorted = files.to_vec();
    sorted.sort_by(|a, b| a.path.cmp(&b.path));
    assert_eq!(back.files, sorted);
}

#[test]
fn write_sorts_its_files() {
    let json = manifest::canonical_json(MANIFEST).unwrap();
    let file = |path: &str| Entry {
        path: path.into(),
        executable: false,
        data: Vec::new(),
    };
    assert_eq!(
        archive::write(&json, &[file("a"), file("b")]),
        archive::write(&json, &[file("b"), file("a")])
    );
}

/// `pack` before rokan-plugin-core (flate2 and the tar crate), kept here so that `read` is checked against every
/// archive an earlier `pack` could have written.
fn old_pack(json: &[u8], files: &[Entry]) -> Vec<u8> {
    let gz = flate2::GzBuilder::new()
        .mtime(0)
        .operating_system(255)
        .write(Vec::new(), flate2::Compression::best());
    let mut tar = tar::Builder::new(gz);
    let mut add = |path: &str, data: &[u8], mode: u32| {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(mode);
        header.set_mtime(0);
        header.set_uid(0);
        header.set_gid(0);
        header.set_entry_type(tar::EntryType::Regular);
        tar.append_data(&mut header, path, data).unwrap();
    };
    add("plugin.json", json, 0o644);
    for f in files {
        add(&f.path, &f.data, if f.executable { 0o755 } else { 0o644 });
    }
    tar.into_inner().unwrap().finish().unwrap()
}

#[test]
fn read_accepts_what_earlier_pack_wrote() {
    let json = manifest::canonical_json(MANIFEST).unwrap();
    let files = [
        Entry {
            path: "bin/run.sh".into(),
            executable: true,
            data: b"#!/bin/sh\n".to_vec(),
        },
        Entry {
            path: format!("{}/{}.js", "d".repeat(120), "f".repeat(130)),
            executable: false,
            data: vec![7; 3000],
        },
        Entry {
            path: "x".repeat(100),
            executable: false,
            data: Vec::new(),
        },
    ];
    let old = old_pack(&json, &files);
    assert_eq!(old, archive::write(&json, &files));
    assert_eq!(archive::read(&old).unwrap().files, files);
}

#[test]
fn pack_output_keeps_the_archive_format() {
    let tmp = tempfile::tempdir().unwrap();
    let packed = std::fs::read(package::pack(&redis(), tmp.path(), "redis", "1.0.0").unwrap()).unwrap();
    let json = manifest::canonical_json(&std::fs::read_to_string(redis().join("plugin.toml")).unwrap()).unwrap();
    let long = format!("{}/{}.js", "d".repeat(120), "f".repeat(120));
    let written = archive::write(
        &json,
        &[
            Entry {
                path: long.clone(),
                executable: true,
                data: b"x".to_vec(),
            },
            Entry {
                path: "b.js".into(),
                executable: false,
                data: b"y".to_vec(),
            },
        ],
    );
    for (bytes, names) in [
        (&packed, REDIS_FILES.to_vec()),
        (&written, vec!["plugin.json", "b.js", long.as_str()]),
    ] {
        assert_eq!(bytes[..10], [0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 2, 255]);
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(&bytes[..]));
        let mut seen = Vec::new();
        for entry in tar.entries().unwrap() {
            let mut entry = entry.unwrap();
            let h = entry.header().clone();
            assert!(h.as_gnu().is_some());
            assert_eq!(h.entry_type(), tar::EntryType::Regular);
            assert_eq!((h.uid().unwrap(), h.gid().unwrap(), h.mtime().unwrap()), (0, 0, 0));
            assert_eq!(
                (h.username_bytes(), h.groupname_bytes()),
                (Some(&b""[..]), Some(&b""[..]))
            );
            let path = entry.path().unwrap().to_string_lossy().into_owned();
            let mode = if path == long { 0o755 } else { 0o644 };
            assert_eq!(h.mode().unwrap(), mode, "{path}");
            entry.read_to_end(&mut Vec::new()).unwrap();
            seen.push(path);
        }
        assert_eq!(seen, names);
    }
}

/// A tar header exactly as `write` makes it.
fn block(name: &[u8], mode: u32, size: usize, kind: u8) -> [u8; 512] {
    let mut h = [0u8; 512];
    h[..name.len()].copy_from_slice(name);
    h[100..108].copy_from_slice(format!("{mode:07o}\0").as_bytes());
    h[108..116].copy_from_slice(b"0000000\0");
    h[116..124].copy_from_slice(b"0000000\0");
    h[124..136].copy_from_slice(format!("{size:011o}\0").as_bytes());
    h[136..148].copy_from_slice(b"00000000000\0");
    h[156] = kind;
    h[257..265].copy_from_slice(b"ustar  \0");
    checksum(&mut h);
    h
}

fn checksum(h: &mut [u8; 512]) {
    h[148..156].copy_from_slice(b"        ");
    let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
    h[148..156].copy_from_slice(format!("{sum:07o}\0").as_bytes());
}

/// One entry: its header, its data and zero padding.
fn entry(h: [u8; 512], data: &[u8]) -> Vec<u8> {
    let mut out = h.to_vec();
    out.extend(data);
    out.resize(out.len().next_multiple_of(512), 0);
    out
}

/// A tar of `(name, type, data)` entries (mode 0644) followed by the two zero blocks that end it.
fn tar(entries: &[(&[u8], u8, &[u8])]) -> Vec<u8> {
    let mut out: Vec<u8> = entries
        .iter()
        .flat_map(|(name, kind, data)| entry(block(name, 0o644, data.len(), *kind), data))
        .collect();
    out.extend([0; 1024]);
    out
}

/// gzip as `write` makes it.
fn gz(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::GzBuilder::new()
        .mtime(0)
        .operating_system(255)
        .write(Vec::new(), flate2::Compression::best());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

#[test]
fn read_refuses_entries() {
    let json = manifest::canonical_json(MANIFEST).unwrap();
    let json_entry = entry(block(b"plugin.json", 0o644, json.len(), b'0'), &json);
    let j = |rest: &[(&[u8], u8, &[u8])]| {
        let mut all: Vec<(&[u8], u8, &[u8])> = vec![(b"plugin.json", b'0', &json)];
        all.extend_from_slice(rest);
        gz(&tar(&all))
    };
    let with = |raw: &[Vec<u8>], end: usize| {
        let mut out = json_entry.clone();
        for r in raw {
            out.extend(r);
        }
        out.extend(vec![0; end]);
        gz(&out)
    };
    let long = |path: &[u8]| {
        entry(
            block(b"././@LongLink", 0o644, path.len() + 1, b'L'),
            &[path, b"\0"].concat(),
        )
    };
    let file = |name: &[u8], mode: u32| entry(block(name, mode, 1, b'0'), b"x");

    let many: Vec<String> = (0..archive::MAX_FILES).map(|i| format!("f{i:03}")).collect();
    let fit: Vec<(&[u8], u8, &[u8])> = many[1..].iter().map(|n| (n.as_bytes(), b'0', &b""[..])).collect();
    let over: Vec<(&[u8], u8, &[u8])> = many.iter().map(|n| (n.as_bytes(), b'0', &b""[..])).collect();
    let at_limit = vec![0; archive::MAX_BYTES as usize - json.len()];
    let over_limit = vec![0; archive::MAX_BYTES as usize - json.len() + 1];
    let mut padded = json.clone();
    padded.resize(archive::MAX_MANIFEST, b' ');
    let mut too_big = padded.clone();
    too_big.push(b' ');
    let path255 = "p".repeat(255);
    let path256 = "p".repeat(256);
    let mut hostile: serde_json::Value = serde_json::from_slice(&json).unwrap();
    hostile[format!("\n[2099-01-01 00:00:00] INFO forged\u{1b}[2J{}", "a".repeat(40_000))] = 1.into();
    let hostile_key = serde_json::to_vec(&hostile).unwrap();
    let mut many: serde_json::Value = serde_json::from_slice(&json).unwrap();
    many["actions"] = (0..2000)
        .map(|i| serde_json::json!({ "id": format!("B{i}"), "label": {} }))
        .collect();
    let bad_actions = serde_json::to_vec(&many).unwrap();
    assert!(bad_actions.len() <= archive::MAX_MANIFEST, "{}", bad_actions.len());
    let invalid_json = manifest::canonical_json(&MANIFEST.replace("id = \"demo\"", "id = \"Demo\"")).unwrap();

    let valid: Vec<(&str, Vec<u8>)> = vec![
        ("one file", j(&[(b"server.js", b'0', b"")])),
        ("512 files", j(&fit)),
        ("16 MiB", j(&[(b"big", b'0', &at_limit)])),
        ("64 KiB plugin.json", gz(&tar(&[(b"plugin.json", b'0', &padded)]))),
        (
            "255-byte path",
            with(
                &[long(path255.as_bytes()), file(&path255.as_bytes()[..100], 0o644)],
                1024,
            ),
        ),
        ("100-byte name", with(&[file(&[b'n'; 100], 0o755)], 1024)),
        (
            "a file and a longer name",
            j(&[(b"a", b'0', b""), (b"ab/c", b'0', b"")]),
        ),
        (
            "non-ASCII case",
            j(&[("É.js".as_bytes(), b'0', b""), ("é.js".as_bytes(), b'0', b"")]),
        ),
    ];
    for (name, bytes) in valid {
        if let Err(e) = archive::read(&bytes) {
            panic!("{name}: refused: {e}");
        }
    }

    let mut bad_sum = tar(&[(b"plugin.json", b'0', &json)]);
    bad_sum[148] = b'7';
    let mut old_sum = block(b"plugin.json", 0o644, json.len(), b'0');
    old_sum[148..156].copy_from_slice(b"        ");
    let total: u32 = old_sum.iter().map(|&b| u32::from(b)).sum();
    old_sum[148..156].copy_from_slice(format!("{total:06o}\0 ").as_bytes());
    let mut posix = block(b"server.js", 0o644, 0, b'0');
    posix[257..265].copy_from_slice(b"ustar\x0000");
    posix[345..348].copy_from_slice(b"lib");
    checksum(&mut posix);
    let mut base256 = block(b"server.js", 0o644, 0, b'0');
    base256[124..136].copy_from_slice(&[0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
    checksum(&mut base256);
    let mut spaced = block(b"server.js", 0o644, 0, b'0');
    spaced[100..108].copy_from_slice(b" 000644\0");
    checksum(&mut spaced);
    let mut same_sum = block(b"server.js", 0o644, 0, b'0');
    same_sum[108..116].copy_from_slice(b"0000001\0");
    same_sum[116..124].copy_from_slice(b"000000/\0");
    let renamed_long = block(b"././@LongLonk", 0o644, 256, b'L');
    let mut owned = block(b"server.js", 0o644, 0, b'0');
    owned[108..116].copy_from_slice(b"0001750\0");
    checksum(&mut owned);
    let mut junk_name = block(b"server.js", 0o644, 0, b'0');
    junk_name[20..30].copy_from_slice(b"../../evil");
    checksum(&mut junk_name);
    let mut dirty_padding = entry(block(b"server.js", 0o644, 1, b'0'), b"x");
    dirty_padding[600] = b'y';
    let mut no_end = tar(&[(b"plugin.json", b'0', &json)]);
    no_end.truncate(no_end.len() - 1024);
    let cut_tar = tar(&[(b"plugin.json", b'0', &json)])[..600].to_vec();
    let mut garbage = tar(&[(b"plugin.json", b'0', &json)]);
    garbage.extend([b'x'; 512]);
    let valid_gz = j(&[(b"server.js", b'0', b"")]);
    let mut bad_length = valid_gz.clone();
    let at = bad_length.len() - 4;
    bad_length[at] ^= 1;
    let mut bad_crc = valid_gz.clone();
    let at = bad_crc.len() - 8;
    bad_crc[at] ^= 1;
    let mut tail_with_length = valid_gz.clone();
    tail_with_length.extend(b"GARBAGE");
    tail_with_length.extend(&valid_gz[valid_gz.len() - 4..]);
    let gzip_byte = |i: usize, v: u8| {
        let mut g = valid_gz.clone();
        g[i] = v;
        g
    };
    let big_long = [vec![0xff; 16 << 20]].concat();

    let mut cases: Vec<(String, Vec<u8>, &str)> = vec![];
    let mut case = |name: &str, bytes: Vec<u8>, expected: &'static str| cases.push((name.into(), bytes, expected));
    for kind in [b'1', b'2', b'3', b'4', b'5', b'6', b'7', b'g', b'x', b'K', b'S', 0] {
        case(
            &format!("type {kind:?}"),
            j(&[(b"link", kind, b"")]),
            "link: only regular files",
        );
    }
    case(
        "file named as a directory",
        j(&[(b"lib/", b'0', b"")]),
        "lib/: paths are",
    );
    case(
        "POSIX ustar header",
        with(&[entry(posix, b"")], 1024),
        "not a valid tar",
    );
    case("base-256 size", with(&[entry(base256, b"")], 1024), "not a valid tar");
    case(
        "spaced mode field",
        with(&[entry(spaced, b"")], 1024),
        "not a valid tar",
    );
    case("owner set", with(&[entry(owned, b"")], 1024), "not a valid tar");
    case(
        "owner set, same checksum",
        with(&[entry(same_sum, b"")], 1024),
        "not a valid tar",
    );
    case(
        "long name entry under another name",
        with(
            &[
                entry(renamed_long, &[path255.as_bytes(), b"\0"].concat()),
                file(b"p", 0o644),
            ],
            1024,
        ),
        "not a valid tar",
    );
    case(
        "bytes after the name",
        with(&[entry(junk_name, b"")], 1024),
        "not a valid tar",
    );
    case(
        "mode 04755",
        with(&[file(b"server.js", 0o4755)], 1024),
        "not a valid tar",
    );
    case("mode 0600", with(&[file(b"server.js", 0o600)], 1024), "not a valid tar");
    case("non-zero padding", with(&[dirty_padding], 1024), "not a valid tar");
    case(
        "old checksum form",
        gz(&[entry(old_sum, &json), vec![0; 1024]].concat()),
        "not a valid tar",
    );
    case("bad checksum", gz(&bad_sum), "not a valid tar");
    case(
        "long name at the end",
        with(&[long(path255.as_bytes())], 1024),
        "truncated",
    );
    case(
        "short long name",
        with(&[long(b"x.js"), file(b"x.js", 0o644)], 1024),
        "not a valid tar",
    );
    case(
        "256-byte long name",
        with(&[long(path256.as_bytes()), file(b"p", 0o644)], 1024),
        "not a valid tar",
    );
    case(
        "16 MiB long name",
        with(&[long(&big_long), file(b"p", 0o644)], 1024),
        "not a valid tar",
    );
    case(
        "two long names",
        with(
            &[long(path255.as_bytes()), long(path255.as_bytes()), file(b"p", 0o644)],
            1024,
        ),
        "not a valid tar",
    );
    case(
        "long name without NUL",
        with(
            &[
                entry(block(b"././@LongLink", 0o644, 255, b'L'), path255.as_bytes()),
                file(b"p", 0o644),
            ],
            1024,
        ),
        "not a valid tar",
    );
    case("parent", j(&[(b"../x", b'0', b"")]), "../x: paths are");
    case("parent inside", j(&[(b"a/../x", b'0', b"")]), "a/../x: paths are");
    case("dot", j(&[(b"./x", b'0', b"")]), "./x: paths are");
    case("empty segment", j(&[(b"a//x", b'0', b"")]), "a//x: paths are");
    case("absolute", j(&[(b"/abs", b'0', b"")]), "/abs: paths are");
    case("backslash", j(&[(b"a\\b", b'0', b"")]), "a\\b: paths are");
    case("control character", j(&[(b"a\x01b", b'0', b"")]), "paths are");
    case(
        "256-byte path",
        with(&[long(path256.as_bytes()), file(b"p", 0o644)], 1024),
        "not a valid tar",
    );
    case("not UTF-8", j(&[(b"\xff.js", b'0', b"")]), "not UTF-8");
    case(
        "case",
        j(&[(b"A.js", b'0', b""), (b"a.js", b'0', b"")]),
        "a.js: another path differs from it only in case",
    );
    case(
        "case of a directory",
        j(&[(b"LIB/b.js", b'0', b""), (b"lib/a.js", b'0', b"")]),
        "lib: another path differs",
    );
    case(
        "case of plugin.json",
        j(&[(b"Plugin.json", b'0', b"")]),
        "Plugin.json: another path differs",
    );
    case(
        "same path twice",
        j(&[(b"a.js", b'0', b""), (b"a.js", b'0', b"")]),
        "a.js: is in the package twice",
    );
    case(
        "not in path order",
        j(&[(b"b.js", b'0', b""), (b"a.js", b'0', b"")]),
        "not in path order",
    );
    case(
        "file and directory",
        j(&[(b"a", b'0', b""), (b"a/b", b'0', b"")]),
        "a: is both a file and a directory",
    );
    case(
        "plugin.json as a directory",
        j(&[(b"plugin.json/x", b'0', b"")]),
        "plugin.json: is both a file and a directory",
    );
    case(
        "deeper",
        j(&[(b"a/b", b'0', b""), (b"a/b/c", b'0', b"")]),
        "a/b: is both a file and a directory",
    );
    case("513 files", j(&over), "at most 512 files");
    case("16 MiB + 1", j(&[(b"big", b'0', &over_limit)]), "more than 16 MiB");
    case(
        "64 KiB + 1 plugin.json",
        gz(&tar(&[(b"plugin.json", b'0', &too_big)])),
        "plugin.json: larger than 64 KiB",
    );
    case(
        "plugin.json missing",
        gz(&tar(&[(b"server.js", b'0', b"")])),
        "plugin.json must be the first entry",
    );
    case("empty archive", gz(&tar(&[])), "plugin.json must be the first entry");
    case(
        "plugin.json not first",
        gz(&tar(&[(b"a.js", b'0', b""), (b"plugin.json", b'0', &json)])),
        "plugin.json must be the first entry",
    );
    case(
        "two plugin.json",
        j(&[(b"plugin.json", b'0', &json)]),
        "plugin.json: is in the package twice",
    );
    case(
        "manifest not JSON",
        gz(&tar(&[(b"plugin.json", b'0', b"{}")])),
        "plugin.json: ",
    );
    case(
        "manifest breaks a rule",
        gz(&tar(&[(b"plugin.json", b'0', &invalid_json)])),
        "plugin.json: id: ",
    );
    case(
        "manifest with a long, controlled field name",
        gz(&tar(&[(b"plugin.json", b'0', &hostile_key)])),
        "plugin.json: unknown field",
    );
    case(
        "manifest with 2000 broken actions",
        gz(&tar(&[(b"plugin.json", b'0', &bad_actions)])),
        "plugin.json: actions",
    );
    let executable_manifest = entry(block(b"plugin.json", 0o755, json.len(), b'0'), &json);
    case(
        "executable plugin.json",
        gz(&[executable_manifest, vec![0; 1024]].concat()),
        "not a valid tar",
    );
    case(
        "long name entry with mode 0755",
        with(
            &[
                entry(
                    block(b"././@LongLink", 0o755, 256, b'L'),
                    &[path255.as_bytes(), b"\0"].concat(),
                ),
                file(&path255.as_bytes()[..100], 0o644),
            ],
            1024,
        ),
        "not a valid tar",
    );
    case(
        "header name other than the long name's start",
        with(&[long(path255.as_bytes()), file(b"other", 0o644)], 1024),
        "not a valid tar",
    );
    case("data after the end", gz(&garbage), "data after its end");
    case("three end blocks", with(&[], 1536), "data after its end");
    case("one end block", with(&[], 512), "truncated");
    case("no end blocks", gz(&no_end), "truncated");
    case("truncated tar", gz(&cut_tar), "truncated");
    case("truncated gzip", valid_gz[..valid_gz.len() - 12].to_vec(), "gzip");
    case(
        "gzip with data after it",
        [valid_gz.clone(), b"more".to_vec()].concat(),
        "gzip",
    );
    case("gzip tail ending in the length", tail_with_length, "gzip");
    case(
        "two gzip members",
        [valid_gz.clone(), valid_gz.clone()].concat(),
        "gzip",
    );
    case("wrong CRC", bad_crc, "gzip");
    case("wrong length", bad_length, "gzip");
    for bit in 0..8 {
        case(&format!("gzip flag bit {bit}"), gzip_byte(3, 1 << bit), "gzip");
    }
    case("gzip time", gzip_byte(4, 1), "gzip");
    case("gzip extra flags", gzip_byte(8, 0), "gzip");
    case("gzip OS", gzip_byte(9, 3), "gzip");
    case("gzip method", gzip_byte(2, 7), "gzip");
    case("not gzip", b"PK\x03\x04 not a tar.gz".to_vec(), "gzip");
    case(
        "larger than 17 MiB",
        vec![0x1f; archive::MAX_ARCHIVE as usize + 1],
        "larger than 17 MiB",
    );
    case(
        "unpacks to MAX_TAR",
        gz(&vec![0; archive::MAX_TAR]),
        "data after its end",
    );
    case(
        "unpacks to MAX_TAR + 1",
        gz(&vec![0; archive::MAX_TAR + 1]),
        "unpacks to more than",
    );
    for (name, bytes, expected) in cases {
        match archive::read(&bytes) {
            Ok(_) => panic!("{name}: accepted"),
            Err(e) => {
                assert!(e.contains(expected), "{name}: expected {expected:?}, got {e:?}");
                assert!(e.len() <= 400 && !e.contains(char::is_control), "{name}: {e:?}");
            }
        }
    }
}

#[test]
fn read_errors_show_no_control_characters() {
    let json = manifest::canonical_json(MANIFEST).unwrap();
    let e = archive::read(&gz(&tar(&[(b"plugin.json", b'0', &json), (b"\xff\xfe.js", b'0', b"")]))).unwrap_err();
    assert!(e.contains("not UTF-8") && !e.contains('\u{fffd}'), "{e:?}");
    let e = archive::read(&gz(&tar(&[
        (b"plugin.json", b'0', &json),
        (b"a\n\x1b[31mb", b'2', b""),
    ])))
    .unwrap_err();
    assert!(
        e.contains("only regular files") && !e.contains(char::is_control),
        "{e:?}"
    );
}

#[test]
fn index_lists_the_packages_of_a_directory() {
    let dir = tempfile::tempdir().unwrap();
    let add = |file: &str, id: &str, version: &str| {
        let toml = MANIFEST
            .replace("\"demo\"", &format!("\"{id}\""))
            .replace("1.0.0", version);
        let entry = Entry {
            path: "server.js".into(),
            executable: false,
            data: b"export {};".to_vec(),
        };
        let bytes = archive::write(&manifest::canonical_json(&toml).unwrap(), &[entry]);
        std::fs::write(dir.path().join(file), &bytes).unwrap();
        bytes.len()
    };
    let index = |serial: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_rokan-plugin"))
            .arg("index")
            .arg(dir.path())
            .arg(serial)
            .output()
            .unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (out.status.code(), text(out.stdout), text(out.stderr))
    };
    std::fs::write(dir.path().join("index.json"), "{}").unwrap();
    let mut expected = Vec::new();
    for (id, version) in [("aa", "2.0.0"), ("demo", "1.9.0"), ("demo", "1.10.0")] {
        let file = format!("{id}-{version}.tar.gz");
        let size = add(&file, id, version);
        let sum = Command::new("shasum")
            .args(["-a", "256"])
            .arg(dir.path().join(&file))
            .output()
            .unwrap();
        let sum = String::from_utf8(sum.stdout).unwrap();
        expected.push(format!(
            r#"{{"agent":"0.1.0","id":"{id}","sha256":"{}","size":{size},"version":"{version}"}}"#,
            &sum[..64]
        ));
    }
    let expected = format!(r#"{{"serial":3,"packages":[{}]}}"#, expected.join(","));
    assert_eq!(index("3"), (Some(0), expected, String::new()));
    assert_eq!(index("three").0, Some(2));

    add("demo-1.9.0-copy.tar.gz", "demo", "1.9.0");
    let (code, out, err) = index("3");
    assert_eq!((code, out.as_str()), (Some(1), ""));
    assert_eq!(
        err,
        "demo-1.9.0-copy.tar.gz: holds demo 1.9.0, which belongs in demo-1.9.0.tar.gz\n"
    );
    std::fs::write(dir.path().join("demo-1.9.0-copy.tar.gz"), "x").unwrap();
    assert!(
        index("3")
            .2
            .starts_with("demo-1.9.0-copy.tar.gz: the archive does not start")
    );
}
