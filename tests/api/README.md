# server.js contract cases

Each case is `cases/<name>.js`, used as `server.js` next to the files in `package/`, and `cases/<name>.json`, an
array of calls made against it in order. A call is:

| Key | Meaning |
|---|---|
| `call` | `install`, `queries.<id>`, `actions.<id>`, `services`, `logs` and so on |
| `args` | the action's arguments (omitted: none) |
| `old_version` | `ctx.old_version` for `update` |
| `source_version` | `ctx.source_version` (omitted: `null`) |
| `stop_services` | `true`: the caller stops and disables the managed services before `uninstall` |
| `ok` | the expected result: `null` for lifecycle functions and actions, `{ rows, truncated, invalid }` for queries, the entry list for `services` and `logs` |
| `error` | the expected `{ "kind", "message" }`; without `message` only the kind is compared |
| `logs` | the expected `rokan.log` entries, in order, compared entry by entry |
| `within` | the call must finish within this many seconds |
| `host` | the call acts on the machine (needs root, writes outside the data directory, runs `systemctl`): run only as root on Linux with `ROKAN_CONTRACT_DISPOSABLE=1`, otherwise skip and report it |
| `setup` | if this call does not give the expected result, stop the case: its remaining calls are not run |
| `not_on` | package managers on whose hosts the call is skipped (and reported) |

Every call starts a fresh engine with the same data directory, which is also the working directory, so later calls
see files earlier calls wrote. Calls run against `package/plugin.json`, generated from `package/plugin.toml`; a case
may bring its own manifest as `cases/<name>.toml`, generated into `cases/<name>.plugin.json` and used in place of
`package/plugin.json`. The JSON files are committed (hosts that run the cases need not read TOML) and regenerated
with `rokan-plugin manifest <dir | file.toml>`; a test in `tools/` fails when one is out of date. Before a case runs,
`@RUN@` in its manifest, `.js` and `.json` is replaced by a name unique to that run (letters, digits and `-`), so
whatever a `host` case creates on the machine has a fresh name and the case removes only that.

`ROKAN_CONTRACT_DISPOSABLE=1` says the machine is a throwaway container. Without it, `host` calls never run, as root
or not; the runner lists every skipped call. Any implementation of the contract (the developer tool, the agent) must pass all
cases. Both make calls through `rokan-plugin-core`, whose runner (`core/tests/contract.rs`, over `../tests/api` from
the crate, so a repository that vendors the crate with this directory runs the same file) runs them:
`cargo test -p rokan-plugin-core --features engine`.

[`os-release.json`](os-release.json) holds `/etc/os-release` texts with the `ID` and `VERSION_ID` values
(`ctx.distro`, `ctx.distro_version`) every implementation must read from them; the same runner checks
`call::os_release` against it.
