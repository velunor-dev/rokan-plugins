# Testing a plugin locally

`rokan-plugin` (in [`tools/`](../tools)) checks, packs and runs plugins without Rokan. Build it with the pinned
toolchain from the repository root:

```sh
cargo build --release          # target/release/rokan-plugin
```

## Check and pack

```sh
rokan-plugin check plugins/redis      # every rule in manifest.md, package.md, server-js.md and ui-js.md
rokan-plugin pack plugins/redis       # writes ./redis-<version>.tar.gz after the same checks
```

`check` prints one problem per line and exits 1 when there are any. It loads the scripts but runs no plugin
function.

```sh
rokan-plugin manifest plugins/redis   # prints plugin.json, as pack would put it in the archive
```

`manifest` takes a plugin directory or a `.toml` file, checks the manifest rules and prints the canonical
`plugin.json` without a trailing newline. The contract cases run from committed `plugin.json` files made this way
(see below).

## Type-check (optional)

Scripts that start with `// @ts-check` and import their types from [`rokan.d.ts`](rokan.d.ts) can be checked by the
TypeScript compiler, if you have it; nothing is compiled. `lib` must not include the DOM, which the engine lacks:

```sh
tsc --noEmit --allowJs --checkJs --strict --target es2023 --module esnext --moduleResolution bundler \
  --lib es2023 --typeRoots /nonexistent plugins/redis/*.js
```

## Run a function

```sh
rokan-plugin run [--data <dir>] [--old-version <version>] [--source-version <version>] [--stop-services]
                 <dir> <function> [json-args]
```

- `<dir>` is a plugin source directory (`plugin.toml`) or an unpacked package (`plugin.json`).
- `<function>` is `prepare`, `install`, `update`, `uninstall`, `queries.<id>` or `actions.<id>`. As the agent does,
  a lifecycle function the script does not export is skipped, and `update` without an exported `update` runs
  `install` with `ctx.old_version` set.
- `<function>` may also be `services` or `logs`: the entries of those blocks as the agent would show them, `from`
  queries run and their names put through the host's rules ([manifest.md](manifest.md#services-and-logs)), such as
  `{"ok": [{"unit": "postgresql.service", "managed": true, "available": true}, …]}` or
  `{"ok": [{"source": "/var/log/postgresql/postgresql-17-main.log", "available": true}, …]}`; the full entry shapes
  are in [manifest.md](manifest.md#services-and-logs).
- `--stop-services` (with `uninstall` only) runs `systemctl disable --now` on each managed service before the
  function, as the agent does when the user chooses to stop them; if one fails, the call ends with that error (kind
  `fail`) and the function does not run. Without it services are left alone.
- `json-args` is the action's form values as a JSON object, `row` included for row actions:
  `rokan-plugin run plugins/postgresql actions.drop_role '{"row":"app"}'`.
- `--data` sets the data directory (default `/var/lib/rokan-plugin/<id>`, created with mode 0700);
  `--old-version` sets `ctx.old_version` and is required for `update` (an update always replaces some version) and
  refused for every other function.
- `--source-version` sets `ctx.source_version`, as if the software had been installed from the plugin's official source
  ([manifest.md](manifest.md#sources)) in that version, and with it which services are managed. Pass it to every call of
  such an installation. Any version is accepted, since an update keeps one the plugin no longer offers, but only for a
  plugin with `[[sources]]`.
- `rokan.log` lines go to stderr as they come. The result is one JSON line on stdout: `{"ok": …}` (for queries
  `{"ok": {"rows": […], "truncated": false, "invalid": []}}`) or `{"error": {"kind": "args" | "fail" | "script" | "timeout",
  "message": "…"}}`; the exit status is 0 or 1.

`run` behaves like the agent for one call ([server-js.md](server-js.md)): it checks the arguments against the
manifest, starts the engine in a new session with the cleared environment, enforces the time limit, kills the
process group afterwards and applies the query result rules. It does not install packages or manage services, and it
runs the scripts from the source directory. To go through an installation by hand, do what the agent would: `run <dir>
prepare`, install the manifest's packages, `run <dir> install`, then `systemctl enable --now` each managed service
(`unit` entries). Uninstalling with every box ticked is `run --stop-services <dir> uninstall`, then removing the
packages the installation added. The agent's commands, all with `LC_ALL=C`:

| | Install | Remove |
|---|---|---|
| apt | `apt-get update --error-on=any`, then `apt-get install -y --no-remove -o APT::Cmd::Pattern-Only=true <packages>` | `dpkg --no-act --remove <packages>`, then `dpkg --remove <packages>` |
| dnf | `dnf install -y --setopt=install_weak_deps=False <packages>` | `rpm -e <packages>` |
| pacman | `pacman -S --needed --noconfirm <packages>`, refused while upgrades are pending | `pacman -R --noconfirm <packages>` |

With an official source, write its files as [manifest.md](manifest.md#sources) describes and install the source's
`packages` instead of the manifest's.

Only the declared packages are removed, with those of an official apt source that came with them and depend on them, and
none that another installed package needs: what else they brought along stays.

Secrets typed into `json-args` end up in your shell history and the process list of your test machine; use throwaway
values.

## In a container

Plugins need a real init system, so run systemd in a privileged container. Use one image per package manager the
plugin supports: the same software differs between distributions in its paths, its unit names, what the package sets up
and its default access rules.

```dockerfile
FROM debian:13-slim
ENV container=docker
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends systemd systemd-sysv \
    && rm -rf /var/lib/apt/lists/* /usr/sbin/policy-rc.d
STOPSIGNAL SIGRTMIN+3
ENTRYPOINT ["/lib/systemd/systemd"]
```

Removing `policy-rc.d` lets package installation start services, as on a real host.

```dockerfile
FROM rockylinux/rockylinux:10
ENV container=docker
RUN dnf -y install systemd procps-ng && dnf clean all
STOPSIGNAL SIGRTMIN+3
ENTRYPOINT ["/usr/lib/systemd/systemd"]
```

```dockerfile
FROM archlinux:latest
ENV container=docker
RUN pacman -Syu --noconfirm
STOPSIGNAL SIGRTMIN+3
ENTRYPOINT ["/usr/lib/systemd/systemd"]
```

Arch has x86_64 images only. Emulated on an arm64 machine, systemd does not start in it and pacman needs
`DisableSandbox` in `/etc/pacman.conf`; packages and scripts can still be tried there with `sleep infinity` as the
entrypoint, services cannot.

```sh
docker build -t plugin-test .
docker run -d --name plugin-test --privileged --cgroupns=host --tmpfs /run --tmpfs /tmp \
  -v "$PWD/plugins:/plugins:ro" -v "$PWD/<static binary>:/usr/local/bin/rokan-plugin:ro" plugin-test
docker exec plugin-test sh -c 'apt-get update && apt-get install -y --no-remove redis-server'
docker exec plugin-test rokan-plugin run /plugins/redis queries.status
docker rm -fv plugin-test
```

The binary must be a static Linux build for the container's architecture. On a Mac, use zig as the C compiler for
the embedded QuickJS. Cargo's `cc` passes `--target=<rust triple>`, which zig does not accept, so wrap it:

```sh
cat > zigcc-aarch64 <<'EOF'
#!/bin/sh
for a in "$@"; do case "$a" in --target=*) ;; *) set -- "$@" "$a" ;; esac; shift; done
exec zig cc -target aarch64-linux-musl "$@"
EOF
chmod +x zigcc-aarch64
bin="$(rustc --print sysroot)/lib/rustlib/aarch64-apple-darwin/bin"
CC_aarch64_unknown_linux_musl="$PWD/zigcc-aarch64" AR_aarch64_unknown_linux_musl="$bin/llvm-ar" \
CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER="$bin/rust-lld" \
  cargo build --release --target aarch64-unknown-linux-musl
```

Use `x86_64` in both places for an Intel host. Build tests in release mode: zig turns on the undefined-behaviour
sanitizer in debug builds, and its runtime is not linked.

## Scenario scripts

[`tests/e2e/`](../tests/e2e) holds one script per plugin that installs it as the agent would and runs every query and
action against the real software, asserting results, file bytes and service state; it exits non-zero when any
assertion fails. Run one with the static binary in a throwaway container:

```sh
tests/e2e/run.sh plugin-test redis target/aarch64-unknown-linux-musl/release/rokan-plugin
tests/e2e/run.sh plugin-test redis target/aarch64-unknown-linux-musl/release/rokan-plugin 8.10
```

The last argument picks a version from the plugin's official source. `install_packages` in `lib.sh` then writes the
source as the agent does, and `system_update` runs an ordinary update of the whole system; after each, the packages have
to be of that version and nothing outside `take` may have come from the source. Both scripts run on the Debian images,
PostgreSQL's on Rocky Linux too, and Redis's there with an official version only.

## The contract cases

[`tests/api/`](../tests/api) holds the `server.js` contract as data: a small `server.js` per case and the calls to
make with their expected results, errors and log lines. They run in the shared crate `rokan-plugin-core`
([`core/`](../core)), through the same `call::call` that `rokan-plugin run` and the agent use, with a test-only
engine binary:

```sh
cargo test -p rokan-plugin-core --features engine
```

The cases read the committed `tests/api/package/plugin.json` and `tests/api/cases/<name>.plugin.json`, so hosts
without a TOML parser run them too; after editing one of their `.toml` sources, regenerate its JSON as the failing
`contract_package_json_is_current` test says (`rokan-plugin manifest tests/api/package > tests/api/package/plugin.json`).
Calls marked `host` act on the machine (they need root, write under `/var/log`, put a stand-in `systemctl` on
`PATH`), so they run only as root on Linux with `ROKAN_CONTRACT_DISPOSABLE=1`; set it only in a throwaway container,
for example when running the release test binary (build it with the zig wrapper above;
`cargo test -p rokan-plugin-core --features engine --release --target aarch64-unknown-linux-musl --no-run` prints
its path after "Executable"):

```sh
docker run --rm --init -e ROKAN_CONTRACT_DISPOSABLE=1 -v "$PWD:$PWD" debian:13-slim "$PWD/<path of tests/contract.rs>"
```

`--init` matters: killed processes left behind by a script are reparented to PID 1, and the test binary as PID 1
would never reap them, so `exec_leftover` would still see its leftover.

Without it they are skipped and listed on stderr. The agent must pass the same cases.

## Before submitting a plugin

- `rokan-plugin check` passes.
- Every query and action has been run in a container for each package manager you can reach, including the failure
  paths (wrong input, service stopped, running twice).
- The plugin page still makes sense with `ui.js` deleted.
- Secrets reach no command line, log or generated SQL ([server-js.md](server-js.md#secrets)).
- The README says which distributions were tested and which were not.
