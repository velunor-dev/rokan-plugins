# PostgreSQL

Installs PostgreSQL from the distribution's packages, or a chosen version from the official source, and manages its
databases and roles from the Rokan plugin page.

| Package manager | Package | Cluster | Tested |
|---|---|---|---|
| apt (Debian, Ubuntu) | `postgresql` | created by the package | Debian 12 (PostgreSQL 15), Debian 13 (PostgreSQL 17) |
| dnf (Fedora, RHEL) | `postgresql-server` | `postgresql-setup --initdb` on install | Rocky Linux 10 (PostgreSQL 16); Fedora not run |
| pacman (Arch) | `postgresql` | `initdb` in `/var/lib/postgres/data` on install | PostgreSQL 18, without systemd (emulated) |

## The official source

Choosing a version when installing adds the project's own repositories ([PGDG](https://www.postgresql.org/download/))
for that major version, as [manifest.md](../../docs/manifest.md#sources) describes. It then stays on that version:
minor releases arrive with system updates. Data is not migrated between versions.

| Package manager | Offered | Package | Cluster and service | Tested |
|---|---|---|---|---|
| apt | 15 to 19 on Debian 12 and 13, Ubuntu 22.04, 24.04 and 26.04 | `postgresql-<version>` | as the distribution's | Debian 12 and 13 on ARM64: 18 in full, 15, 16, 17 and 19 installed and queried; Ubuntu and x86-64 not run |
| dnf | 15 to 19 on RHEL 9 and 10 and their rebuilds, 15 to 18 on 8 | `postgresql<version>-server` | `/var/lib/pgsql/<version>/data`, initialised on install; `postgresql-<version>.service` | Rocky Linux 10 on ARM64: 18 in full, 15, 16, 17 and 19 installed and queried; 8, 9 and x86-64 not run |

The versions are those both the x86-64 and the ARM64 repositories hold (2026-12-26). `pgdg-deb.asc` signs the apt
source; `pgdg-rpm.asc` holds the two keys of the dnf repositories, for x86-64 and for ARM64.

On Debian, 18 and 19 recommend `postgresql-<version>-jit`, which is installed along and depends on the server. Rokan
removes it together with the server.

## The page

- Service status, start and stop: the managed service, and on Debian and Ubuntu each cluster's own unit
  (`postgresql@17-main.service`) as `pg_lsclusters` lists them. The log: each cluster's log file on Debian and Ubuntu,
  the journal of the managed service elsewhere.
- **Databases**: name, owner and size, with **New database** (the owner is picked from the roles, or typed) and
  **Delete** (forced: open connections are closed; needs PostgreSQL 13, which RHEL 8 and Ubuntu 20.04 lack). The
  `postgres` database is kept, because the plugin and most tools connect to it. A database whose name the page cannot
  pass back safely (such as one with a space) is listed without actions.
- **Roles**: name, whether it can log in, whether it is a superuser, with **New role** (a login role with a password),
  **Change password** and **Delete**. PostgreSQL refuses to delete a role that still owns something and says what.
- Port 5432/tcp, for the firewall prompt. The server listens only on localhost until its configuration says otherwise.

## How it talks to PostgreSQL

Everything runs through `psql` as the `postgres` system user over the local socket. The SQL is fixed text; names are
passed as psql variables and quoted by psql. Passwords go to psql's `\password` on stdin, which sends the server only
the password already encrypted the way the server's `password_encryption` says: a SCRAM-SHA-256 verifier by default
since PostgreSQL 14 (checked on Debian 12 and 13), an MD5 hash where that setting says `md5`. The password never
appears on a command line, in SQL text or in the server log (checked with `log_statement = all`).

## Services and the lifecycle

`postgresql.service` is the managed service (`postgresql-<version>.service` with the official dnf source): installing
the plugin enables and starts it, and uninstalling stops and disables it only when the user chooses to. On Debian and
Ubuntu starting it starts the clusters whose `start.conf` says `auto` (Debian's rule): a `manual` or `disabled` cluster
is never started by the plugin. Without the option to stop services, uninstalling touches no cluster; with it, stopping
`postgresql.service` stops every running cluster, `manual` ones the user started included, since each cluster's unit is
part of it. The per-cluster units, from `pg_lsclusters`, are only shown with their own start, stop and restart buttons,
because `postgresql.service` itself stays "active" while a cluster is stopped. Each cluster logs to its own file under
`/var/log/postgresql/`; a cluster whose data directory or log path contains a space cannot be read from `pg_lsclusters`
reliably, and its log is shown as unavailable.

On Fedora, RHEL and Arch, `install` initialises a cluster only when the data directory has none (`PG_VERSION`
missing); if `PG_VERSION` exists but cannot be read, it stops and says so rather than initialise over it. The cluster
it initialises gets Debian's access rules, system accounts over the local socket and passwords over TCP, so the roles
made on the page can sign in. The access rules of an existing cluster are left alone.

## Tests

`tests/e2e/postgresql.sh` runs every query and action in a Debian or Rocky Linux systemd container, with the
distribution's packages or the official source ([testing.md](../../docs/testing.md)), after a system update, including
rows that vanished before their action ran and uninstall with and without stopping the service; on Debian also a
`manual` cluster and a cluster with a space in its paths.
