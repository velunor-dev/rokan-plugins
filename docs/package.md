# Packages

`rokan-plugin pack <dir>` checks the plugin and writes `<id>-<version>.tar.gz` into the current directory, through a
temporary file that is renamed into place. The current directory may not be the plugin directory or anywhere inside
it (the next `pack` would collect the archive), so run it from outside: `rokan-plugin pack plugins/redis`. The
package is what the user confirms and what the agent installs; the same sources always produce the same bytes, so its
SHA-256 identifies a release.

## Contents

- `plugin.json`, first: the manifest as JSON, object keys sorted, no whitespace ([manifest.md](manifest.md)).
- Every other file of the plugin directory, in byte order of the path, except:
  - `plugin.toml` (replaced by `plugin.json`) and `README.md` (for people browsing the repository, not the app);
  - any file or directory whose name starts with `.`.
- A `plugin.json` in the source directory is an error.

Typical files: `server.js`, `ui.js`, `icon.svg`, further `.js` modules that `server.js` imports, data files the scripts read
from `ctx.package_dir`, the public keys of official package sources; for a local plugin, its themes.

## Limits

A package that breaks any of these is refused whole, by `check`, `pack`, the apps and the agent:

- Regular files and directories only: no symlinks, devices, sockets or pipes.
- Paths are relative, UTF-8, at most 255 bytes, without empty, `.` or `..` segments (so no leading, trailing or
  doubled `/`), backslashes or control characters.
- No two paths that differ only in ASCII letter case (including directory names and the generated `plugin.json`);
  other letters are compared as they are, so `É.js` and `é.js` are two files.
- No path that is also the directory of another (`a` and `a/b`).
- At most 512 files, `plugin.json` included.
- At most 16 MiB of file contents in total, `plugin.json` included; `plugin.json` at most 64 KiB.
- Every `key` of [`[[sources]]`](manifest.md#sources) is a file of the package holding PGP public keys, and every one of
  [`themes`](manifest.md#local-plugins) a file of the package holding a JSON object.
- A local plugin has no `server.js` or `ui.js`. Any other plugin has a `server.js` or a manifest that names packages,
  services, ports, logs, queries or actions.
- A file or directory that cannot be read (opened, for files) stops the package; nothing is left out silently.

`check` works on exactly these files: `server.js`, `ui.js` and `icon.svg` count only under those exact names (a
`Server.js` is a data file, even on a disk that ignores case), and `server.js` imports resolve against this set, so
an import of a file `pack` leaves out (such as one under a directory whose name starts with `.`) is reported before
packing.

## Archive format

gzip (header time 0, unknown OS, best compression, no optional fields) around a GNU tar with one regular-file entry
per file in the order above, no directory entries, time 0, owner and group 0 without names, mode 0755 for files with
any execute bit in the source and 0644 otherwise, a path over 100 bytes as a GNU long-name entry (`././@LongLink`,
type `L`) before its file, zero padding, and two zero blocks at the end. The agent makes every unpacked file
root-owned.

Byte by byte: the gzip header is `1f 8b 08 00 00 00 00 00 02 ff`, then one raw deflate stream, then the CRC-32 and
the length of the tar, little-endian. Each tar header is 512 bytes, zero except: the name (the path, or its first
100 bytes moved back to the start of a UTF-8 character when it is longer), NUL-padded; mode as 7 octal digits and a
NUL (`0000644`, `0000755`); owner and group as `0000000` and a NUL; size as 11 octal digits and a NUL; time as
`00000000000` and a NUL; checksum as 7 octal digits and a NUL (the sum of the header's bytes with the checksum field
counted as spaces); type `0`; magic `ustar  ` and a NUL (GNU). A long path is preceded by an entry with the same
fields, named `././@LongLink`, mode `0000644`, type `L`, whose data is the whole path and a NUL. Data is padded with
zeros to 512 bytes; `plugin.json` has mode 0644.

This is the package format, not tar or gzip in general: it is defined as what `pack` writes, and the agent and the
apps accept exactly that and refuse anything else, even what `tar` would unpack (a third-party writer is not
supported). `plugin.json` is parsed rather than compared with its canonical form, and any valid deflate stream is
accepted. That includes other gzip headers or several gzip members, data
after the end, a wrong CRC or length, ustar or pax headers, base-256 or differently padded numbers, other entry types
(links, devices, directories), other modes, owners or times, and files out of order. Archives made by every earlier
`pack` are byte for byte in this format.

## `icon.svg`

Optional; at most 32 KiB of UTF-8 SVG. The apps tint it with the text color, so it draws only with `currentColor`
(every `fill`, `stroke` and `color` attribute is `currentColor` or `none`). It may not contain `<script`, `<image`,
`<foreignObject`, `<style`, `style=`, `href=` or `url(`. Design it on a 24 × 24 view box.

## Catalog index

`rokan-plugin index <dir> <serial>` prints the index of an online catalog for the packages in `<dir>`, without a
trailing newline:

```json
{"serial":3,"packages":[{"agent":"0.1.1","id":"redis","sha256":"…","size":20480,"version":"1.1.0"}]}
```

It reads every `.tar.gz` in the directory as the apps would and stops at the first one they would refuse, or whose name
is not the one `pack` gave it, so no id and version can be listed twice. Entries are sorted by id, then version; `agent`
is the manifest's, `size` is in bytes. Raise the serial number with every index you publish: an app refuses one lower
than the last it saw. Several versions of a plugin may be listed, for apps whose agent is too old for the newest.
Signing and uploading the index are separate steps.
