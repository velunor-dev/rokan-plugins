# `server.js` reference

`server.js` is optional. With it, the plugin can do what the manifest cannot: initialise data, read and change
configuration, return data for the page's blocks and carry out its buttons. The agent runs it on the server **as
root**, in a JavaScript engine embedded in the agent (QuickJS-NG, ES2023 and later), so it behaves the same on every
host. The install confirmation tells the
user exactly that, and Rokan does not limit what the script does.

The contract on this page is pinned down by the cases in [`tests/api/`](../tests/api); the agent and
`rokan-plugin run` both have to pass them. [`rokan.d.ts`](rokan.d.ts) types everything on this page; plain JavaScript
files use it with `// @ts-check` (see the plugins in this repository). Nothing is compiled or bundled: the package
holds the `.js` files the engine runs.

## Shape

`server.js` is an ES module. It may export only these names:

```js
// @ts-check
/** @typedef {import("../../docs/rokan").Context} Context */

export function install(ctx) {}            // optional: prepare, install, update, uninstall

export const queries = {                   // one function per [[queries]] in plugin.toml
  /** @param {Context} ctx */
  roles(ctx) {
    return [{ name: "postgres", login: true }];
  },
};

export const actions = {                   // one per [[actions]]; args.row for row actions
  drop_role(ctx, args) {
    rokan.fail("Not today.");
  },
};
```

- `prepare`, `install`, `update`, `uninstall`: functions.
- `queries`, `actions`: objects whose keys match the manifest's ids exactly and whose values are functions; `check`
  reports both missing and extra ones. Only the object's own properties count: what it inherits (`constructor` from
  `Object.prototype`, a method of its prototype) is not exported.
- Nothing else, including `export default`. Keep helpers unexported.
- Functions are synchronous. One that returns a promise (an `async` function) fails as a script error.

Other `.js` files of the package can be imported with static `import` statements and relative paths
(`import { quote } from "./lib/sql.js"`), never leaving the package. Bare names (`"fs"`), URLs and dynamic `import()`
are refused. Each module is evaluated once per call.

Loading the module must have no side effects: the agent loads it afresh for every call, and `check` loads it with a
`rokan` object whose functions refuse to work.

## When each function runs

| Function | When | Time limit | Arguments |
|---|---|---|---|
| `prepare(ctx)` | install and update, before system packages are installed | 30 min | — |
| `install(ctx)` | install, after the packages and before the services are enabled and started | 30 min | — |
| `update(ctx)` | update, after the packages; `install` runs instead when there is no `update` | 30 min | — (`ctx.old_version` is set) |
| `uninstall(ctx)` | uninstall, after the managed services are stopped and disabled (if the user asked), before packages are removed (if the user asked) | 30 min | — |
| `queries.<id>(ctx)` | when the page opens, after an action, on refresh; never on a timer | 30 s | — |
| `actions.<id>(ctx, args)` | when the user confirms the button or form | 30 s, or 30 min with `long = true` | the form values |

Dispatch is the caller's job (the agent, and `rokan-plugin run`): a lifecycle function the script does not export
is skipped, and an update of a script without `update` calls `install` instead, with `ctx.old_version` set, so
`install` can tell a fresh installation from an update.

The manifest has no conditions on distributions. A plugin that cannot support a host its package manager covers (an
old release, a distribution that ships different packages) refuses it in `prepare`, before anything is installed,
with `rokan.fail` and a message that says what is supported.

Each step of installation, update and uninstall that fails ends the operation there, and nothing after it runs; the
user retries from that step. That includes the caller's own steps: when the user asked to stop the managed services
on uninstall and stopping one fails, the services after it are not asked, `uninstall` does not run and the operation
ends with that error (kind `fail`). The services already stopped stay stopped and disabled: nothing is rolled back.

`uninstall` removes only what the plugin itself created (its own files, users or settings). It must not stop,
disable or delete what was there before or what the user made with the software: services (the caller decides
whether to stop the managed ones), data directories, databases, clusters, configuration the package owns.

Uninstalling after a failed update runs the `uninstall` of the version that is still installed, not the new one's, so
a new version should add lasting things to the system as late as it can.

Every function must be safe to run again: after an interruption the user retries from the failed step. Long tasks
(installation and `long` actions) can be cancelled. When a call ends (the function returned, failed, timed out or was
cancelled), the agent has sent SIGKILL to the call's process group and reaped the engine process. Programs started by
`rokan.exec` are in that group, so the same kill reaches them and what they left behind; a process that moved itself
to another process group or session (`setsid`, a daemonising program) is not reached. Anything meant to keep running
must be a systemd service.

The unpacked package directory changes with every version: never refer to it from systemd units, cron or other
lasting places; copy what must stay to the data directory or a system location.

## `ctx`

A frozen object describing the call (assigning to it throws `TypeError`):

| Key | Type | Value |
|---|---|---|
| `id` | string | Plugin id. |
| `version` | string | Plugin version being run. |
| `package_dir` | string | Absolute path of this version's unpacked package (root-owned, read-only by convention). |
| `data_dir` | string | Absolute path of the plugin's own data directory (mode 0700). Kept across versions; removed on uninstall only if the user asks. |
| `package_manager` | string | `apt`, `dnf` or `pacman`. |
| `distro` | string or null | `ID` from `/etc/os-release` (`debian`, `ubuntu`, `fedora`, `rocky`, `arch` …). |
| `distro_version` | string or null | `VERSION_ID` from `/etc/os-release` (`12`, `24.04`, `9.5`; none on Arch). Use it in `prepare` to refuse a release the plugin does not support. |
| `arch` | string | `x86_64` or `aarch64`. |
| `source_version` | string or null | The version the user chose from the plugin's official package source ([manifest.md](manifest.md#sources)), such as `18`; `null` for the system's own packages. The same in every call for as long as the plugin is installed. |
| `old_version` | string or null | The version being replaced, during `update` only. |

`rokan-plugin run` sets `package_manager` to null on a host with none of the three (such as a Mac).

`distro` and `distro_version` are read from `/etc/os-release` by these rules, which every implementation shares
(cases in [`tests/api/os-release.json`](../tests/api/os-release.json)): lines are `KEY=value` after trimming
surrounding whitespace, lines starting with `#` are ignored; a value is taken as it is, or from inside `'single
quotes'` literally, or from inside `"double quotes"` with `\"`, `\\`, `\$` and `` \` `` standing for the second
character; when a key is assigned more than once the last assignment wins; an empty value, a missing key or a missing
file is `null`.

## `args`

An object of the action's field values by field id: strings for `text`, `secret` and `choice`, integers for `number`,
booleans for `bool`. Row actions also get `args.row`, the row identifier (a string). The agent has already checked
every value against the manifest ([manifest.md](manifest.md#actions)); values still come from a user, so pass them
to programs as separate arguments, as psql variables, as stdin, never by building shell or SQL text.

## Environment

- The function runs in a child process of the agent, in a new session (no controlling terminal) and its own process
  group, as root, with `umask 022`, the data directory as working directory and exactly these variables:
  `PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin`, `LC_ALL=C`, `HOME=<data_dir>`,
  `DEBIAN_FRONTEND=noninteractive`. Programs started by `rokan.exec` inherit all of it.
- The call and its values arrive on the child's stdin, never in the environment or on a command line.
- The language's built-ins only: `Object`, `Array`, `String`, `Number`, `Math`, `JSON`, `Date`, `RegExp`, `Map`,
  `Set`, typed arrays, `Proxy`, `Reflect`, `Promise`, `WeakRef` and so on, plus the `rokan` object. There is no
  `eval`, no `Function` constructor (any way of reaching it throws `TypeError: code cannot be generated from
  strings`), no `console`, `print`, `require`, `process`, `fetch`, timers or `queueMicrotask`. Use `JSON.parse` and
  `JSON.stringify` for JSON.
- Limits per call: 128 MiB of engine memory (exceeding it throws `InternalError: out of memory`), the function's
  time limit (the engine stops the script, and the call ends as `timeout`), and the engine's stack depth
  (`RangeError: Maximum call stack size exceeded`). Time spent waiting in `rokan.exec` counts. Once the limit has
  passed, no `rokan` function starts (each throws) and any error ends the call as `timeout`; a result the function
  still returns within 2 seconds of the limit stands. A program `rokan.exec` started before the limit keeps running,
  and may act, until it ends or the call's process group is killed, at most 2 seconds after the limit. A `services` or
  `logs` listing is one call: all its queries share one limit.

## The `rokan` object

`rokan` is frozen. Its functions throw ordinary `Error`s (`rokan.exec: …`), which `try`/`catch` can catch; uncaught,
they end the call as a script error reported with the position of the innermost `.js` frame
(`server.js:12: rokan.exec: …`). Wrong argument types throw `TypeError`.

### `rokan.exec(program, args, opts) -> result`

Runs a program directly, without a shell, and waits for it.

- `program`: a name looked up in `PATH`, or an absolute path.
- `args`: an array of strings, passed one argument each; may be omitted or `[]`.
- `opts` (optional object):
  - `stdin` (string): written to the program's standard input; without it stdin is `/dev/null`. Use it for secrets.
  - `timeout` (number of seconds, > 0): the program is killed when it runs longer, and `rokan.exec` throws.
    Without it only the function's own limit applies.
  - `user` (string): run as this system user: its uid, primary gid and supplementary groups, `HOME` set to its home
    directory, working directory `/`.
  - Any other key is an error.
- Returns `{ code, stdout, stderr }`. A non-zero exit is not an error. A program killed by a signal has
  `code` 128 + signal. Output is decoded as UTF-8, invalid sequences replaced with U+FFFD.
- Throws when: the program cannot be started (`cannot run "x": No such file or directory (os error 2)`), unknown user
  (`no user "x"`), the timeout expired (`"x" did not finish within 5 s`), a bad option, an argument holding a NUL character.
- A program that exits while a process it started still holds its output open: `rokan.exec` returns about a second
  later with what it has read. That process is killed when the call ends, as long as it is still in the call's
  process group.
- Programs never have a terminal. Tools that prompt read their answers from stdin, as psql's `\password` and
  `redis-cli --askpass` do.

### `rokan.read(path) -> string | null`

The whole file as text, or `null` when it does not exist. Relative paths are relative to the data directory. A file
that is not valid UTF-8 throws (`rokan.read: <path>: not valid UTF-8 (invalid byte at offset 2)`) rather than being
decoded with replacements, so a script never writes back bytes it did not see; tell the user the file needs editing
by hand. Other failures throw too (`rokan.read: <path>: <reason>`). There is no bytes API yet; one will be added
when a plugin needs it.

### `rokan.write(path, text, opts)`

Replaces the file atomically with `text` encoded as UTF-8: a temporary file in the same directory is written, synced, given its mode and owner,
and renamed over `path`; the directory is synced too. The parent directory must exist. `path` must not be a
directory, symlink or other special file.

- `opts` (optional object of strings): `mode` (octal, 3 or 4 digits: `"0640"`), `owner` (user name), `group` (group
  name). Anything else is an error.
- An existing file keeps its mode, owner and group unless `opts` says otherwise; a new file is 0644 and owned by root.

### `rokan.log(text)`

Sends one entry (any value, converted with `String`) to the output the user sees (shown live during installation and
long actions, kept with the task's output). An entry may hold several lines. The runtime removes every control
character except the newline before the entry is stored or shown, so what is kept is exactly what is displayed.
An entry longer than 1024 bytes is cut like a query string: to its first 1024 bytes, moved back to the start of a
UTF-8 character, followed by `…`. A call keeps at most 1000 entries; the 1001st is replaced by "Further log output
was dropped: a call keeps at most 1000 entries.", later entries are dropped, and the call goes on. No entry, however
long, fails the call. Log command output line by line rather than as one entry.

### `rokan.fail(message)`

Ends the call with a message for the user. Use it for every expected failure ("role "x" already exists"); script
errors are reported as such and tell the user the plugin is broken. It throws an `Error` whose `name` is `RokanFail`,
so `try`/`catch` can catch it; uncaught, it ends the call as `fail` with the message alone.

## Results

**Queries** return an array of rows; each row is an object from column id to a string, number or boolean (`null` or
a missing key is an empty cell). In a `status` query whose values a form edits, an empty cell means "not set": call
`rokan.fail` when a setting cannot be read, or saving the form would clear it. The result goes through `JSON.stringify` first, so `undefined` cells vanish and
non-finite numbers become `null`. A result larger than 2 MiB as `JSON.stringify` returns it is a script error
("the query result is larger than 2 MiB"), however much the cuts below would leave; page through large data or
return less. The agent then:

- drops keys that are not declared columns, without looking at what they hold;
- checks every row returned, past the first 1000 too, before anything is cut: a row that is not an object, or a
  declared column's cell of the wrong type, anywhere, is a script error. `number` and `bytes` cells must be numbers
  and `bool` cells booleans (a number in a `text` column becomes its text);
- checks each table row's identifier (first column) as returned, before any cut and against every row returned. A
  row whose identifier is missing, breaks the column's `chars` and `max`, or is the same as another row's (including
  a row past the first 1000) is still shown, but is listed in `invalid` and gets no row actions;
- keeps the first 1000 rows, and cuts a string longer than 1024 bytes to its first 1024 bytes, moved back to the
  start of a UTF-8 character, followed by `…` (so a cut string can be up to 1027 bytes); either marks the result as
  truncated, which the page shows. A cut identifier ends in `…`, which no `chars` set contains, so it never becomes a
  valid one, and no two rows with actions share an identifier.

The result is `{ rows, truncated, invalid }`, where `invalid` holds the zero-based indexes of those rows in `rows`
(always empty for status queries).

When a row action runs, the agent checks `args.row` against the column's `chars` and `max` only. Whether that row
still exists is the script's business (it can vanish between listing and clicking): look it up and `rokan.fail` with
a clear message when it is gone.

Anything else returned (a string, nested objects or arrays in cells) is a script error. Return `[]` for no rows.

**Actions and installation functions** succeed by returning; what they return is ignored. They fail through
`rokan.fail` or an error.

## Errors the user can see

| Kind | Cause |
|---|---|
| `args` | The call was refused before running: unknown query or action, a value that breaks the manifest. |
| `fail` | `rokan.fail(message)`: the message is shown as is. |
| `script` | An uncaught exception, a missing function, a `server.js` or package directory that cannot be read, a promise returned, a result of the wrong shape, the engine dying. Shown as a plugin fault with the message. |
| `timeout` | The function ran past its limit and was stopped, or failed after it (a `rokan` function called after the limit throws). |
| `cancelled` | The user cancelled a long task; a call already cancelled when it is made does not start. |

## Secrets

Values of `secret` fields reach the script only through `args`. Keep them off command lines (other users can see
those in the process list), out of `rokan.log`, out of `rokan.fail` messages and out of SQL or shell text. Pass them
on stdin (`opts.stdin`) to a program that reads them from there, or write them into a file whose mode keeps them
private (`rokan.write` keeps an existing file's mode). The agent never records argument values.

## Rules for official plugins

Reviewed by hand before a plugin ships with Rokan: functions can run again safely; arguments and passwords are handled
as above; `permissions` matches what the scripts do; downloads come from the software's official package repository
through the package manager, or are checked against a fixed hash; SSH, the firewall and nginx configuration are left
alone (Rokan changes those itself with a timed confirmation); `uninstall` removes only what the plugin added.
