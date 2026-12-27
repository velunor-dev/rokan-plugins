---
name: rokan-plugin
description: Use when making, changing or reviewing a Rokan plugin, or turning server software into one ("a plugin for MariaDB", "manage Memcached from Rokan", "a Rokan theme") - plugin.toml, server.js, ui.js, rokan-plugin check, pack or run.
---

# Making a Rokan plugin

A host plugin installs server software, from the distribution's packages or the software's official source, and gives it
a page in Rokan. Its script runs as root on other people's servers. Build it on what you saw each distribution do, not on
what the software's manual says.

A local plugin adds themes or quick commands to Rokan itself. It is a manifest with `themes` or `[[commands]]` and the
theme files, without scripts: read "Local plugins" in `docs/manifest.md`, skip the steps below, run `rokan-plugin check`
and `pack`, and try it with Install from File. One plugin cannot be both.

Paths are relative to the root of the plugin repository. Read what you need before writing:

| For | Read |
|---|---|
| packages, official sources, services, ports, logs, tables, forms, themes, quick commands | `docs/manifest.md` |
| `server.js`: when each function runs, `rokan.*`, results, secrets, rules for official plugins | `docs/server-js.md` |
| `ui.js` | `docs/ui-js.md` |
| containers, the agent's own package commands, scenario scripts | `docs/testing.md` |
| an example with tables, users and passwords / with settings of a running server | `plugins/postgresql/` / `plugins/redis/` |

## Steps

**1. Fill in this table from containers**, one per package manager, before writing anything. Install and remove with the
agent's commands from `docs/testing.md`. It decides the manifest and most of the script.

| | apt | dnf | pacman |
|---|---|---|---|
| package and version | | | |
| unit; does the package start it? | | | |
| set-up needed before the first start | | | |
| config file, its owner and mode; may the service write it (its user, the unit's `ProtectSystem`)? | | | |
| listens on; who gets in without a password; does a password work? | | | |
| log | | | |
| removal: exit status, what stays | | | |

A package manager whose distributions lack the package gets no key in `[packages]`.

When the request names a version the distributions lack, add `[[sources]]` and fill in a column for each source too: its
paths, programs and units usually differ from the distribution's. Take the public key from the software's own site,
compare its fingerprint with the one published there, and list in `releases` only versions you saw in the source.

**2. Settle the page.** One query or action for each thing the request names. Package, service, port and log need no
script, so begin with the manifest alone and add `server.js` for the rest.

**3. Write the manifest, then the script.** Keep what differs between distributions, and with `ctx.source_version`
between sources, in one table at the top of `server.js`. Where a default in your table breaks something the page offers, `install` corrects it on a fresh set-up,
leaves one that already holds data alone, and `uninstall` takes the correction back.

**4. Write `tests/e2e/<id>.sh`** for the whole life of the plugin, in this order: the agent's install command, `install`
twice, enable the service, every query, every action and its refusals, a service restart after which the changes are
still there, every query with the service stopped, `uninstall --stop-services`, the agent's remove command, package
gone. Check each action with the software's own client, as a user of the software would connect, not by the reply alone.

**5. Run it on every package manager in `[packages]`**, and once more with `--source-version` for each entry of
`[[sources]]`: afterwards run a system update and check that the major version stayed and that nothing outside `take`
came from the source. Then `rokan-plugin pack` and Install from File in Rokan on a test host.

## Finished when

- `rokan-plugin check` passes, and the scenario script passes on each system.
- The passwords the script used are in no file under `/var/log` and the data directory, and not in the journal.
- `plugins/<id>/README.md` has a row for each package manager: package, unit, config file, and what ran there, removal
  included. Write "not run" for anything that did not run, Install from File included, and repeat it in your report.

## Seen before

| Symptom | Cause |
|---|---|
| removal refused, "is needed by (installed)" (dnf) | the test installed weak dependencies; the agent leaves them out, so must your test |
| removal refused, "depends on" (apt) | a package yours recommends depends on it in turn (`mariadb-server` on Debian 12); declare those too, and refuse in `prepare` a release that lacks them |
| a user made on the page cannot sign in | the distribution's default access rules (PostgreSQL: `ident` on RHEL, `trust` on Arch) |
| every save refused on one distribution | the config file belongs to root, or the unit mounts `/etc` read-only |
| works by hand, fails in the plugin | the script has no terminal, `LC_ALL=C`, and the data directory as working directory and `HOME` |
