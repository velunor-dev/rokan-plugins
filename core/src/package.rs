//! The package archive (docs/package.md in the plugin repository, «Limits» and «Archive format»). `write` makes the
//! reproducible `<id>-<version>.tar.gz` that `pack` saves: gzip (time 0, unknown OS, best compression) around a GNU tar
//! of regular files, `plugin.json` first and the rest in byte order of their paths, owners and times 0, modes 0644 or
//! 0755, paths over 100 bytes as GNU long names, ended by two zero blocks. Its inputs are validated by the caller
//! (`pack` runs `check` and `collect`): unchecked paths, a manifest over 64 KiB or a file of 8 GiB or more make an
//! archive `read` refuses, or a panic.
//! `read` takes an archive apart in memory for the hosts that install it and refuses the whole package on the first
//! broken rule. It accepts what `write` produces, not tar or gzip in general: the 10-byte gzip header `write` emits,
//! one deflate stream (any valid one) used up to its last byte, a matching CRC-32 and length; tar headers that are
//! byte for byte the ones `write` makes for their name, mode, size and type (so no base-256 numbers, no pax or ustar
//! prefix, no other entry types, owners or times), a file header after a long name naming the path's first 100 bytes,
//! `plugin.json` mode 0644, zero padding, files in path order, and exactly two zero blocks at the end. `plugin.json`
//! is parsed, not compared with its canonical form. `check_contents` then holds the files against the manifest,
//! for `read` and for the developer tool: the files it names are there and of their kind (a source's key is one or more
//! armored PGP public key blocks and nothing around them, a theme a JSON object), a plugin for this computer has no
//! scripts, and a plugin does something.
//! Memory stays bounded whatever the input holds: the archive is at most `MAX_ARCHIVE` bytes, it inflates to at most
//! `MAX_TAR`, a long name over the path limit is refused before it is copied, and every error is cut to `MAX_ERROR`
//! bytes with control characters replaced, in one place, whatever produced it (manifest errors included).

use crate::manifest::Manifest;
use serde_json::{Map, Value};
use std::collections::BTreeSet;

pub const MAX_FILES: usize = 512;
pub const MAX_BYTES: u64 = 16 << 20;
pub const MAX_MANIFEST: usize = 64 << 10;
/// The largest `.tar.gz` accepted.
pub const MAX_ARCHIVE: u64 = 17 << 20;
/// The largest tar a valid package makes: its contents, then per file at most 2 KiB of headers and padding (a GNU
/// long name takes two blocks of its own), then the end blocks.
pub const MAX_TAR: usize = MAX_BYTES as usize + MAX_FILES * 2048 + 1024;

const BLOCK: usize = 512;
const NAME: usize = 100;
const MAX_PATH: usize = 255;
/// The longest error `read` returns.
const MAX_ERROR: usize = 400;
const GZIP_HEADER: [u8; 10] = [0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 2, 255];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub executable: bool,
    pub data: Vec<u8>,
}

/// A package read from its archive. `files` excludes `plugin.json`, which is `manifest_json`.
#[derive(Debug)]
pub struct Package {
    pub manifest: Manifest,
    pub manifest_json: Vec<u8>,
    pub files: Vec<Entry>,
}

/// The rules for one package path: relative, at most 255 bytes, no empty, `.` or `..` segments, no backslashes or
/// control characters.
pub fn check_path(path: &str) -> Result<(), String> {
    let ok = path.len() <= MAX_PATH
        && !path.chars().any(|c| c.is_control() || c == '\\')
        && path.split('/').all(|s| !s.is_empty() && s != "." && s != "..");
    if ok {
        Ok(())
    } else {
        Err(
            "paths are relative and at most 255 bytes, without empty, . or .. segments, backslashes or control \
             characters"
                .into(),
        )
    }
}

/// What makes a set of package paths impossible to unpack or ambiguous on a disk that ignores case: a path that is
/// also the directory of another, and a path or directory that differs from another only in ASCII letter case.
/// `plugin.json`, which every package holds, counts first; the rest are compared in byte order.
pub fn clashes<'a>(paths: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let files: BTreeSet<&str> = paths.into_iter().collect();
    let directories: BTreeSet<&str> = files
        .iter()
        .flat_map(|p| p.match_indices('/').map(|(i, _)| &p[..i]))
        .collect();
    let mut errors: Vec<String> = files
        .intersection(&directories)
        .map(|path| format!("{path}: is both a file and a directory of the package"))
        .collect();
    let mut folded = BTreeSet::from(["plugin.json".to_owned()]);
    for path in files.union(&directories).filter(|p| **p != "plugin.json") {
        if !folded.insert(path.to_ascii_lowercase()) {
            errors.push(format!("{path}: another path differs from it only in case"));
        }
    }
    errors
}

pub fn check_contents(m: &Manifest, file: impl Fn(&str) -> Option<Vec<u8>>) -> Vec<String> {
    let mut errors = Vec::new();
    let keys = (m.sources.iter().enumerate()).map(|(i, s)| (&s.key, format!("sources[{i}].key"), true));
    let themes = m.themes.iter().map(|t| (t, "themes".into(), false));
    for (path, by, key) in keys.chain(themes) {
        match file(path) {
            None => errors.push(format!("{path}: named by {by} but not in the package")),
            Some(data) if key && !public_key(&data) => {
                errors.push(format!("{path}: not an ASCII-armored PGP public key"));
            }
            Some(data) if !key && serde_json::from_slice::<Map<String, Value>>(&data).is_err() => {
                errors.push(format!("{path}: not a JSON object"));
            }
            Some(_) => {}
        }
    }
    if m.is_local() {
        for script in ["server.js", "ui.js"].into_iter().filter(|s| file(s).is_some()) {
            errors.push(format!("{script}: a plugin that runs on this computer has no scripts"));
        }
    } else if file("server.js").is_none() && m.host_parts().all(|p| ["requires", "permissions"].contains(&p)) {
        errors.push(
            "the plugin does nothing: it has no server.js, and its manifest names nothing to install, show or add"
                .into(),
        );
    }
    errors
}

fn public_key(data: &[u8]) -> bool {
    std::str::from_utf8(data).is_ok_and(|text| {
        let text = text.trim();
        text.starts_with("-----BEGIN PGP PUBLIC KEY BLOCK-----") && text.ends_with("-----END PGP PUBLIC KEY BLOCK-----")
    })
}

/// The archive of `plugin.json` and `files`, which it writes in byte order of their paths.
pub fn write(manifest_json: &[u8], files: &[Entry]) -> Vec<u8> {
    let mut sorted: Vec<&Entry> = files.iter().collect();
    sorted.sort_by(|a, b| a.path.cmp(&b.path));
    let mut tar = Vec::new();
    append(&mut tar, "plugin.json", false, manifest_json);
    for f in sorted {
        append(&mut tar, &f.path, f.executable, &f.data);
    }
    tar.resize(tar.len() + 2 * BLOCK, 0);
    let mut out = GZIP_HEADER.to_vec();
    out.extend(miniz_oxide::deflate::compress_to_vec(&tar, 9));
    out.extend(crc32(&tar).to_le_bytes());
    out.extend((tar.len() as u32).to_le_bytes());
    out
}

fn append(tar: &mut Vec<u8>, path: &str, executable: bool, data: &[u8]) {
    if path.len() > NAME {
        let name = [path.as_bytes(), &[0]].concat();
        tar.extend(header(b"././@LongLink", 0o644, name.len(), b'L'));
        tar.extend(&name);
        tar.resize(tar.len().next_multiple_of(BLOCK), 0);
    }
    let short = &path[..path.floor_char_boundary(NAME)];
    tar.extend(header(
        short.as_bytes(),
        if executable { 0o755 } else { 0o644 },
        data.len(),
        b'0',
    ));
    tar.extend(data);
    tar.resize(tar.len().next_multiple_of(BLOCK), 0);
}

fn header(name: &[u8], mode: usize, size: usize, kind: u8) -> [u8; BLOCK] {
    let mut h = [0; BLOCK];
    h[..name.len()].copy_from_slice(name);
    octal(&mut h[100..108], mode);
    octal(&mut h[108..116], 0);
    octal(&mut h[116..124], 0);
    octal(&mut h[124..136], size);
    octal(&mut h[136..148], 0);
    h[156] = kind;
    h[257..265].copy_from_slice(b"ustar  \0");
    h[148..156].fill(b' ');
    let sum = h.iter().map(|&b| b as usize).sum();
    octal(&mut h[148..156], sum);
    h
}

/// Zero-padded octal digits followed by NUL, filling the field.
fn octal(field: &mut [u8], value: usize) {
    let (digits, end) = field.split_at_mut(field.len() - 1);
    digits.copy_from_slice(format!("{value:0width$o}", width = digits.len()).as_bytes());
    end[0] = 0;
}

fn crc32(data: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut i = 0;
        while i < 256 {
            let mut c = i as u32;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
                k += 1;
            }
            table[i] = c;
            i += 1;
        }
        table
    };
    !data
        .iter()
        .fold(!0, |c, &b| TABLE[((c ^ u32::from(b)) & 0xff) as usize] ^ (c >> 8))
}

/// The package in `archive`, or why it is refused: a message of at most `MAX_ERROR` bytes with every control
/// character replaced, whatever the archive or its `plugin.json` holds.
pub fn read(archive: &[u8]) -> Result<Package, String> {
    unpack(archive).map_err(|e| {
        let mut shown: String = e.chars().map(|c| if c.is_control() { '\u{fffd}' } else { c }).collect();
        if shown.len() > MAX_ERROR {
            shown.truncate(shown.floor_char_boundary(MAX_ERROR - '…'.len_utf8()));
            shown.push('…');
        }
        shown
    })
}

fn unpack(archive: &[u8]) -> Result<Package, String> {
    if archive.len() as u64 > MAX_ARCHIVE {
        return Err("the archive is larger than 17 MiB".into());
    }
    let mut files = entries(&gunzip(archive)?)?;
    if files.first().is_none_or(|f| f.path != "plugin.json") {
        return Err("plugin.json must be the first entry".into());
    }
    if files[0].data.len() > MAX_MANIFEST {
        return Err("plugin.json: larger than 64 KiB".into());
    }
    if files.len() > MAX_FILES {
        return Err(format!(
            "a package holds at most {MAX_FILES} files, plugin.json included"
        ));
    }
    if files.iter().map(|f| f.data.len() as u64).sum::<u64>() > MAX_BYTES {
        return Err("the package files add up to more than 16 MiB".into());
    }
    let mut seen = BTreeSet::new();
    for f in &files {
        check_path(&f.path).map_err(|e| format!("{}: {e}", f.path))?;
        if !seen.insert(f.path.as_str()) {
            return Err(format!("{}: is in the package twice", f.path));
        }
    }
    if let Some(clash) = clashes(seen).into_iter().next() {
        return Err(clash);
    }
    if files[1..].windows(2).any(|w| w[0].path > w[1].path) {
        return Err("the archive's files are not in path order".into());
    }
    let manifest_json = files.remove(0).data;
    let manifest = Manifest::from_json(&manifest_json).map_err(|e| format!("plugin.json: {e}"))?;
    let errors = manifest.validate();
    if !errors.is_empty() {
        return Err(format!("plugin.json: {}", errors.join("; ")));
    }
    let errors = check_contents(&manifest, |path| {
        files.iter().find(|f| f.path == path).map(|f| f.data.clone())
    });
    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    Ok(Package {
        manifest,
        manifest_json,
        files,
    })
}

fn gunzip(archive: &[u8]) -> Result<Vec<u8>, String> {
    let damaged = || "the archive's gzip data is damaged, truncated or followed by other data".to_string();
    let rest = archive
        .strip_prefix(&GZIP_HEADER)
        .ok_or("the archive does not start with the gzip header pack writes")?;
    let (deflate, trailer) = rest
        .split_at_checked(rest.len().checked_sub(8).ok_or_else(damaged)?)
        .ok_or_else(damaged)?;
    let tar = inflate(deflate)?.ok_or_else(damaged)?;
    if trailer[..4] != crc32(&tar).to_le_bytes() || trailer[4..] != (tar.len() as u32).to_le_bytes() {
        return Err(damaged());
    }
    Ok(tar)
}

/// The raw deflate stream `input`, inflated to at most `MAX_TAR` bytes. `None` when it is damaged, ends early or
/// does not end exactly at the end of `input`.
fn inflate(input: &[u8]) -> Result<Option<Vec<u8>>, String> {
    use miniz_oxide::inflate::TINFLStatus;
    use miniz_oxide::inflate::core::{DecompressorOxide, decompress, inflate_flags};
    let mut out = vec![0; input.len().saturating_mul(2).clamp(BLOCK, MAX_TAR)];
    let mut state = Box::<DecompressorOxide>::default();
    let (mut read, mut written) = (0, 0);
    loop {
        let (status, used, made) = decompress(
            &mut state,
            &input[read..],
            &mut out,
            written,
            inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF,
        );
        read += used;
        written += made;
        match status {
            TINFLStatus::Done => {
                out.truncate(written);
                return Ok((read == input.len()).then_some(out));
            }
            TINFLStatus::HasMoreOutput if out.len() < MAX_TAR => out.resize((out.len() * 2).min(MAX_TAR), 0),
            TINFLStatus::HasMoreOutput => return Err(format!("the archive unpacks to more than {MAX_TAR} bytes")),
            _ => return Ok(None),
        }
    }
}

/// The tar's entries in order, with GNU long names applied.
fn entries(tar: &[u8]) -> Result<Vec<Entry>, String> {
    let truncated = || "the archive is truncated".to_string();
    let invalid = || "the archive is not a valid tar file as pack writes it".to_string();
    let mut out = Vec::new();
    let mut long: Option<String> = None;
    let mut at = 0;
    loop {
        let block = tar.get(at..at + BLOCK).ok_or_else(truncated)?;
        if block.iter().all(|&b| b == 0) {
            let rest = &tar[at..];
            if long.is_some() || rest.len() < 2 * BLOCK {
                return Err(truncated());
            }
            if rest.len() > 2 * BLOCK || rest.iter().any(|&b| b != 0) {
                return Err("the archive has data after its end".into());
            }
            return Ok(out);
        }
        let name = until_nul(&block[..NAME]);
        let kind = block[156];
        let mode = number(&block[100..108]).ok_or_else(invalid)?;
        let size = number(&block[124..136]).ok_or_else(invalid)?;
        if block != header(name, mode, size, kind) {
            return Err(invalid());
        }
        let data = tar
            .get(at + BLOCK..)
            .and_then(|rest| rest.get(..size))
            .ok_or_else(truncated)?;
        let end = at + BLOCK + size.next_multiple_of(BLOCK);
        if tar
            .get(at + BLOCK + size..end)
            .ok_or_else(truncated)?
            .iter()
            .any(|&b| b != 0)
        {
            return Err(invalid());
        }
        at = end;
        if kind == b'L' {
            let path = data
                .strip_suffix(&[0])
                .filter(|_| long.is_none() && name == b"././@LongLink" && mode == 0o644)
                .filter(|p| (NAME + 1..=MAX_PATH).contains(&p.len()))
                .ok_or_else(invalid)?;
            long = Some(utf8(path)?);
            continue;
        }
        let path = match long.take() {
            Some(path) if name == &path.as_bytes()[..path.floor_char_boundary(NAME)] => path,
            Some(_) => return Err(invalid()),
            None => utf8(name)?,
        };
        if kind != b'0' {
            return Err(format!("{path}: only regular files are allowed in a package"));
        }
        if mode != 0o644 && (mode != 0o755 || out.is_empty()) {
            return Err(invalid());
        }
        out.push(Entry {
            path,
            executable: mode == 0o755,
            data: data.to_vec(),
        });
    }
}

fn until_nul(field: &[u8]) -> &[u8] {
    field.split(|&b| b == 0).next().unwrap_or_default()
}

fn utf8(name: &[u8]) -> Result<String, String> {
    String::from_utf8(name.to_vec()).map_err(|e| {
        format!(
            "a path in the archive is not UTF-8 (byte {})",
            e.utf8_error().valid_up_to()
        )
    })
}

/// A numeric header field as `write` makes it: octal digits filling all but the last byte, which is NUL.
fn number(field: &[u8]) -> Option<usize> {
    let (digits, end) = field.split_at(field.len() - 1);
    let octal = end == [0] && digits.iter().all(|b| (b'0'..=b'7').contains(b));
    octal
        .then(|| usize::from_str_radix(std::str::from_utf8(digits).ok()?, 8).ok())
        .flatten()
}
