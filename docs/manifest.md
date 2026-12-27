# Manifest reference (`plugin.toml`)

A plugin runs in one place, decided by what its manifest holds:

- A **host plugin** installs and manages software on the servers the user picks. It has packages, services, ports,
  logs, queries, actions or a `server.js`, which runs there as root.
- A **local plugin** adds themes or quick commands to Rokan on the user's own computer: `themes` and `[[commands]]`
  ([below](#local-plugins)). It is data only and runs no code.

A manifest with content of both kinds is refused, and so is a plugin with none at all.

A plugin is a directory with a manifest, `plugin.toml`, and optionally `server.js`, `ui.js`, `icon.svg`, other
`.js` modules and data files ([package.md](package.md)). Authors write TOML; `rokan-plugin pack` turns it into
`plugin.json` (the same structure as JSON, keys sorted, no whitespace), and the apps and the agent read only that.
`rokan-plugin check` applies every rule on this page; [`schema/plugin.schema.json`](../schema/plugin.schema.json)
gives editors most of them.

Unknown keys are errors everywhere. Validation uses character sets and lengths, never regular expressions, so the
agent, the apps and the tool share one implementation.

## Example

```toml
api = 1
id = "postgresql"
version = "1.0.0"
name = { en = "PostgreSQL", zh-Hans = "PostgreSQL" }
summary = { en = "Relational database", zh-Hans = "关系型数据库" }
author = "Rokan"
agent = "0.1.0"

[packages]
apt = ["postgresql"]
dnf = ["postgresql-server"]
pacman = ["postgresql"]

[[services]]
unit = "postgresql.service"

[[ports]]
port = 5432
protocol = "tcp"
label = { en = "Database" }

[[logs]]
unit = "postgresql.service"

[[queries]]
id = "roles"
label = { en = "Roles" }
columns = [
  { id = "name", label = { en = "Name" }, chars = "A-Za-z0-9_.$-", max = 63 },
  { id = "login", label = { en = "Can log in" }, kind = "bool" },
]

[[actions]]
id = "create_role"
on = "roles"
label = { en = "New role" }
fields = [
  { id = "name", kind = "text", chars = "a-z0-9_", min = 1, max = 63, label = { en = "Name" }, ui = { check = "role_name" } },
  { id = "password", kind = "secret", min = 8, max = 128, label = { en = "Password" } },
]

[[actions]]
id = "drop_role"
on = "roles"
row = true
danger = true
label = { en = "Delete" }
```

The complete plugins in [`plugins/`](../plugins) are the reference examples.

## Common value types

| Type | Rule |
|---|---|
| text table | `{ <language> = "<text>" }`; must have `en`. Language tags are 2–16 characters of `A-Z a-z 0-9 -`, starting with a letter (`en`, `zh-Hans`). Each text is 1 to N characters (N per field below) without control characters. The apps show the current language and fall back to `en`. |
| identifier | 1–32 characters: `a-z` first, then `a-z 0-9 _`. Used for queries, actions, columns and fields; unique within its list. |
| version | `MAJOR.MINOR.PATCH`, each part 1–9 digits without leading zeros. |
| character set (`chars`) | 1–128 printable ASCII characters. `x-y` is a range (`a-z0-9_`); a `-` at the start or end, or not between two characters, is itself. A value is valid when every byte is in the set, so non-ASCII text never passes. |
| per-manager value | either one string for every package manager, or `{ apt = "…", dnf = "…", pacman = "…" }`. Every package manager the plugin supports (see `packages`) needs a value. |
| `ui.js` function name | 1–64 characters: `A-Z a-z _` first, then also `0-9`. Must be exported by `ui.js` ([ui-js.md](ui-js.md)). |

## Top level

| Key | Type | Required | Rule |
|---|---|---|---|
| `api` | integer | yes | Plugin interface version. Must be `1`; the agent and the apps reject versions they do not know. |
| `id` | string | yes | 2–32 characters: `a-z` first, then `a-z 0-9 -`. Globally unique; the package file is `<id>-<version>.tar.gz`. |
| `version` | version | yes | The plugin's own version. Installing a lower version than the installed one is refused. |
| `name` | text table | yes | At most 64 characters per language. |
| `summary` | text table | yes | At most 200 characters per language. |
| `description` | text table | no | At most 2000 characters per language, plain text; newlines are allowed, other control characters are not. Shown on the plugin's page in Rokan; without it the summary is. |
| `author` | string | yes | 1–64 characters without control characters. |
| `agent` | version | yes | Lowest agent version the plugin works with. A local plugin needs it too: Rokan compares it with the agent version it brings along. `description`, `[[sources]]`, `themes` and `[[commands]]` need `0.1.1`: older versions refuse the manifest. |
| `requires` | array of strings | no, `[]` | Host capabilities the plugin needs. Only `"docker"` (Docker and Compose present). No duplicates. |
| `permissions` | array of strings | no, `[]` | What the plugin does that the manifest does not show, listed in the install confirmation. One of `network` (scripts download from the network), `docker` (uses Docker), `system-files` (changes system configuration files), `users` (creates system users), `scheduled` (adds scheduled tasks). No duplicates. Informational only: nothing enforces it. |
| `packages` | table | no | See below. |
| `services` | array of tables | no, at most 8 | See below. |
| `ports` | array of tables | no, at most 16 | See below. |
| `logs` | array of tables | no, at most 8 | See below. |
| `queries` | array of tables | no, at most 16 | See below. |
| `actions` | array of tables | no, at most 32 | See below. |
| `sources` | array of tables | no, one per package manager | See below. |
| `themes` | array of strings | no, at most 32 | [Local plugins](#local-plugins) only. |
| `commands` | array of tables | no, at most 64 | [Local plugins](#local-plugins) only. |

The install confirmation also lists what can be read from the manifest: packages, services, ports and whether the
plugin has `server.js` (which runs as root).

## `[packages]`

```toml
[packages]
apt = ["redis-server"]
dnf = ["valkey"]
pacman = ["valkey"]
```

Keys `apt`, `dnf` and `pacman`, each an array of at most 32 package names (1–128 characters: a letter or digit first,
then letters, digits and `+ . _ -`, not ending in `-`, which `apt-get install` reads as «remove this package»). The
agent installs them with the host's package manager before `install` runs, and on uninstall removes those of them it
added, if the user agrees. On apt it also installs what they recommend and leaves that in place afterwards, so a
recommended package that depends on yours blocks the removal unless you declare it too. On dnf weak dependencies are
left out.

The keys present decide which package managers the plugin supports: a host whose package manager has no key cannot
install the plugin. A key with an empty array means "supported, nothing to install". Without a `[packages]` table, or
with an empty one, every package manager is supported.

## `[[sources]]`

The software's official package source for one package manager. `[packages]` stays the choice "the system's own
packages"; with a source, the user can pick a version from it instead when installing.

```toml
[[sources]]
manager = "apt"
url = "https://packages.example.com/deb"
suite = "{release}"
component = "main"
key = "example-deb.asc"
packages = ["example-server"]
take = ["example", "example-server", "example-tools"]
pin = "6:{version}.*"
releases = { bookworm = ["8.10", "8.8"], trixie = ["8.10", "8.8"] }

[[sources]]
manager = "dnf"
url = "https://download.example.com/{version}/rhel-{release}-$basearch"
key = "example-rpm.asc"
signed_metadata = true
packages = ["example{version}-server"]
take = ["example{version}*"]
services = ["example-{version}.service"]
releases = { "9" = ["18", "17"], "10" = ["18", "17"] }
```

`{version}` stands for the chosen version and `{release}` for the host's release: the code name on Debian and Ubuntu
(`bookworm`), the major version on RHEL, Rocky Linux, AlmaLinux, CentOS and Oracle Linux (`10`). Other distributions
cannot use the source. There are no other placeholders.

| Key | Type | Required | Rule |
|---|---|---|---|
| `manager` | string | yes | `apt` or `dnf`, each at most once, and `[packages]` must have it too. |
| `url` | string | yes | Starts with `https://` and a host name; at most 200 characters of `A-Z a-z 0-9 . _ ~ / : -`, `{version}`, `{release}` and, for dnf only, `$basearch`. |
| `suite`, `component` | string | apt: yes; dnf: not allowed | 1–128 characters of `a-z 0-9 . / -`, `{version}` and `{release}`. |
| `key` | path | yes | A file of the package with the public keys that sign the source: one or more ASCII-armored PGP public key blocks and nothing else. It is confirmed and hashed with the package and never downloaded. |
| `signed_metadata` | boolean | no, `false`; apt: not allowed | The source signs its metadata (`repomd.xml.asc`), so dnf checks that as well as each package. apt always checks it. |
| `packages` | array of 1–32 strings | yes | What is installed in place of `[packages]`: package names as there, with `{version}`. |
| `take` | array of 1–32 strings | yes | The only packages ever taken from the source: names or patterns, 1–128 characters of `A-Z a-z 0-9 . + _ : * -`, `{version}` and `{release}`. Name every package yours depends on that the source has to supply. |
| `pin` | string | no; dnf: not allowed | An apt version pattern, same characters as `take`. For a source that holds several versions under one package name, so that updates stay on the chosen one. |
| `services` | array of at most 8 strings | no | The managed services in place of the fixed `unit` entries of `[[services]]`, with `{version}`. `from` entries stay. Without the key, the fixed entries apply. |
| `releases` | table | yes | The versions on offer for each release, newest first: keys of 1–32 characters `a-z 0-9`, each with at least one version of dot-separated numbers, at most 16 characters, none twice. |

**What the host does with it.** After `prepare`, the agent writes the source, its key and the rules below, refreshes
that source alone and checks its signature. When that fails it takes the files back and the installation stops there;
it never falls back to the system's own packages. The rules keep the rest of the system out of the source's reach:

- apt: everything in the source gets priority 1, and only the packages in `take` get 900, with `pin` only their matching
  versions.
- dnf: `includepkgs` is `take`, `priority=1` puts the source before the system's packages of the same name, package
  signatures are always checked, and module filtering is off for the source. Without the priority, RHEL 10 would install
  its own `postgresql18-server`, laid out differently, whenever its release number sorts higher.

Without them an ordinary system update could replace software with another major version from the source. A package
missing from `take` makes the installation fail, so try every release and version you offer in a container.

The user cannot change the version afterwards; minor versions arrive with system updates. Updating the plugin keeps the
version, even one that `releases` no longer lists, so drop a version there once the source stops maintaining it. The
source is removed when the user uninstalls the plugin together with its packages.

`server.js` reads the choice from `ctx.source_version` ([server-js.md](server-js.md#ctx)). Packages from the official
source often keep their data, programs and configuration elsewhere than the distribution's.

## `[[services]]` and `[[logs]]`

```toml
[[services]]
unit = { apt = "redis-server.service", dnf = "valkey.service", pacman = "valkey.service" }

[[logs]]
unit = "postgresql.service"

[[logs]]
file = { apt = "/var/log/redis/redis-server.log", dnf = "/var/log/valkey/valkey.log", pacman = "/var/log/valkey/valkey.log" }

[[services]]
from = "units"                     # names come from the first column of the table query "units"
```

Each entry has exactly one of:

| Key | Type | Rule |
|---|---|---|
| `unit` | per-manager value | A systemd service: at most 256 characters of `A-Z a-z 0-9 : _ . @ -`, not starting with `-`, ending in `.service` with a non-empty name. No patterns. |
| `file` | per-manager value | `[[logs]]` only. An absolute, normalised path to a log file: `/` and segments of `A-Z a-z 0-9 . _ @ : + -`, no empty, `.` or `..` segments, at most 256 bytes. |
| `from` | query id | A `table` query whose first column holds the names, for names only known on the host (such as Debian's `postgresql@17-main.service`). The query is shown through these blocks, not as a block of its own, so no action may be `on` it, and one query names either services or logs, not both. |

**Which services the lifecycle touches.** Services named with `unit`, or by the `services` of the
[source](#sources) the software came from, are *managed*: the agent enables and starts
them after `install`. On uninstall, stopping and disabling them is the caller's explicit choice, like removing the
packages: the client offers it, unchecked when the software was already on the host before the plugin was installed.
Services are stopped in manifest order. If stopping one fails, the uninstall ends there with that error: the ones
after it are not asked, the script's `uninstall` does not run, and the ones already stopped stay stopped and disabled
(nothing is rolled back).
Services from a `from` query are for display and for the start, stop and restart buttons only: install, update and
uninstall never enable, start, stop or disable them. `uninstall` scripts likewise must not stop or remove what the
plugin did not create.

**What the host does with the names** (the agent, and `rokan-plugin run <dir> services` / `logs`, which list the
blocks as the agent would; the contract case `sources` pins this down):

- A unit name from a query is checked exactly like a fixed one. A row that fails, or that the query result flags
  `invalid` for any other reason ([server-js.md](server-js.md#results)), is shown as unavailable and never passed to
  systemctl.
- A log file, fixed or from a query, is shown only when its path passes the `file` rule above and, after resolving
  symbolic links, is a regular file under `/var/log/`. Anything else (a missing file, a directory, a link leading out
  of `/var/log/`) is shown as "log unavailable" and never opened. The agent checks this again when it opens the file,
  and opens the resolved path, not the one it was given.
- A log entry that is a unit opens Rokan's log section filtered to that unit; a file shows its end.

The entries, in manifest order (the shape `rokan-plugin run … services` and `logs` print, and the cases pin down;
services that a [source](#sources) names in place of the fixed ones come first and look like them): a fixed `unit` is `{ "unit", "managed": true, "available": true }` (for logs `{ "source", "available": true }`); a
fixed `file` is `{ "source", "available" }` by the file rule; a fixed entry with no value for this host's package
manager is left out; each row of a `from` query is `{ "unit", "managed": false, "available" }` or `{ "source",
"available" }`, where a row without a name gives `null` with `"available": false`; a `from` query that fails gives one
entry `{ "from": "<query id>", "error": "<message>" }`, and the other entries are still shown.

The plugin page shows each service's state with start, stop and restart, managed or not.

## `[[ports]]`

| Key | Type | Rule |
|---|---|---|
| `port` | integer | 1–65535. |
| `protocol` | string | `tcp` or `udp`. Each port and protocol pair at most once. |
| `label` | text table | At most 64 characters per language. |
| `current` | `<query>.<column>` | Optional. A `number` column of a `status` query; the port block also shows its current value (Redis: the port the server uses now). |

The declared port is static: it is what the install confirmation shows and what the firewall step offers (unchecked
by default), and the plugin page shows whether it is open. `current` only adds what the server uses now, so a changed
setting is visible next to the declaration. Neither the agent nor scripts touch the firewall.

## `[[queries]]`

A query is a function `queries.<id>` exported by `server.js` that returns rows ([server-js.md](server-js.md)); the page
shows it as a block.

| Key | Type | Required | Rule |
|---|---|---|---|
| `id` | identifier | yes | Unique among queries. |
| `label` | text table | yes | Block title, at most 64 characters. |
| `kind` | string | no, `"table"` | `table`: rows in a table. `status`: the first row as label and value pairs. |
| `columns` | array of tables | yes | 1–8 columns for a `table`, which has to fit a narrow window; 1–16 for a `status`. Below. |

Columns:

| Key | Type | Required | Rule |
|---|---|---|---|
| `id` | identifier | yes | The key in each row. Unique within the query. |
| `label` | text table | yes | At most 64 characters. |
| `kind` | string | no, `"text"` | `text`, `number`, `bytes` (a number shown as a size) or `bool`. |
| `chars`, `max` | character set, integer 1–1024 | first column of a table only, and required there | The first column of a table identifies the row. Rows whose identifier is missing, breaks these rules or is shared are shown without row actions ([server-js.md](server-js.md#results)), and a row action receives the identifier only after the agent checks it again against these rules (not whether the row still exists: that is the script's check). Status queries have no identifier column. |
| `ui.format` | `ui.js` function name | no | Display text for the cell. Without `ui.js` the value is shown by its kind. |

## `[[actions]]`

An action is a button that calls `actions.<id>` exported by `server.js`. With fields, a form opens first.

| Key | Type | Required | Rule |
|---|---|---|---|
| `id` | identifier | yes | Unique among actions. |
| `label` | text table | yes | Button text, at most 64 characters. |
| `on` | identifier | no | The query whose block shows the button. Without it, the button is in the page header. |
| `row` | boolean | no, `false` | A button on each row of the `on` table; the script receives the row's identifier as `args.row`. Needs `on` to name a `table` query. |
| `danger` | boolean | no, `false` | Destructive: the apps confirm with the destructive style first. |
| `confirm` | text table | no | Only with `danger = true`. At most 200 characters per language, shown in that confirmation: what the action can lose (deleted data, a restart that drops connections or data held only in memory). |
| `long` | boolean | no, `false` | Runs as a long task (30 minutes, output shown live, cancellable) instead of within 30 seconds. |
| `fields` | array of tables | no, `[]` | At most 16, below. |

A form opened from a **status** block starts with that block's values, matched by field and column `id`; other forms
start with each field's default. An empty cell means "not set": the field starts empty, and saving sends it empty. A
query that cannot read a setting must therefore end with `rokan.fail` instead of leaving the cell out; the form then
does not open. A switch cannot show "not set", so a form with one opens only when the query gives its value.

Fields:

| Key | Type | Applies to | Rule |
|---|---|---|---|
| `id` | identifier | all | Unique within the action. `row` is reserved. |
| `label` | text table | all | At most 64 characters. |
| `kind` | string | all | `text`, `secret`, `number`, `bool` or `choice`. |
| `chars` | character set | `text`, `choice` with `options_from` (required) | Allowed characters. |
| `min`, `max` | integers | `text`, `secret`: length in characters, `0 <= min <= max`; `max` required, at most 4096 (`text`) or 1024 (`secret`), `min` defaults to 0. `number`: value range, both required, within ±9007199254740991 (`Number.MAX_SAFE_INTEGER`, so every allowed value reaches the script exactly). | |
| `optional` | boolean | `text`, `secret`; default `false` | The empty string is also accepted, whatever `min` says. |
| `options` | array of `{ value, label }` | `choice`: this or `options_from` | 1–64 options; `value` is 1–64 characters of `a-z 0-9 _ . -`, unique; `label` a text table. |
| `options_from` | query id | `choice`: this or `options` | A `table` query; its first column's values are offered as the choices, except rows the result flags `invalid` and values the field's own `chars` and length range would refuse. Free text is still valid input (a client that has not loaded the options shows a text box), so the field then needs `chars` and `max` (and may have `min`) and is checked like a `text` field. |
| `default` | string, integer or boolean | not `secret` | The starting value; must itself be valid. Without it: `""`, `min`, `false` or the first option; a choice with `options_from` and no `default` starts empty, with nothing selected. |
| `ui` | table | all | `visible`, `enabled`, `check`, `default`: `ui.js` function names ([ui-js.md](ui-js.md)). |

Values sent by a client are checked by the agent before the script runs: every field present with the right type, no
other keys, text within `chars` and the length range, secrets free of control characters and within the length range,
numbers whole and in range, choices among the options (or, with `options_from`, within `chars` and the length range). No value may contain a newline, NUL or other control character.

**Fields that `ui.js` can hide or disable** (`ui.visible`, `ui.enabled`) must accept their fixed default, because
the client still sends them and the agent still checks them. A password that is only shown when wanted is therefore
`optional = true`.

## Page layout

The page is built from the manifest alone, before any data arrives:

1. Header: name, version, each service with its state, start and stop, and the actions without `on`.
2. The queries, in manifest order, each with its `on` actions; row actions on each row. Queries named by a `from`
   are shown through the services and logs instead (and carry no actions).
3. Ports (with `current` values), then log links.

There are no other block kinds; a plugin cannot draw its own interface.

## Local plugins

```toml
themes = ["mocha.json", "latte.json"]

[[commands]]
name = { en = "Running containers", zh-Hans = "运行中的容器" }
command = "docker ps"
```

| Key | Type | Rule |
|---|---|---|
| `themes` | array of strings | At most 32 names of `.json` files at the top of the package, none twice. Each holds a JSON object: a Rokan theme, as a custom theme of the user would. They appear in the appearance settings under the plugin's name. |
| `commands` | array of tables | At most 64. `name` is a text table of at most 64 characters, `command` one line of 1–1000 characters without control characters. They appear as a group of their own in the command panel, and choosing one only fills it in: the user runs it. |

A local plugin has none of `requires`, `permissions`, `packages`, `services`, `ports`, `logs`, `queries`, `actions` and
`sources`, and its package holds no `server.js` or `ui.js`. It never sees hosts, keys, files or terminals.
