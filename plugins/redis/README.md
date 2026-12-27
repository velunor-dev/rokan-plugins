# Redis

Installs Redis from the distribution's packages, or a chosen version from the official source, and manages it from the
Rokan plugin page.

| Package manager | Package | Service | Config file | Tested |
|---|---|---|---|---|
| apt (Debian, Ubuntu) | `redis-server` | `redis-server.service` | `/etc/redis/redis.conf` | Debian 12 (Redis 7.0), Debian 13 (Redis 8.0) |
| dnf (Fedora, RHEL 10) | `valkey` | `valkey.service` | `/etc/valkey/valkey.conf` | Rocky Linux 10 (Valkey 8.1); Fedora not run |
| pacman (Arch) | `valkey` | `valkey.service` | `/etc/valkey/valkey.conf` | Valkey 9.2, without systemd (emulated); the unit and its drop-in on Rocky Linux |

Fedora, RHEL 10 and Arch no longer ship Redis; they ship Valkey, the compatible fork, and this plugin manages it in the
same way. The plugin installs wherever the package exists. The service, status and log work with any version;
changing settings needs Redis 7.0 or later, and on an older server the two forms say so and change nothing.

## The official source

Choosing a version when installing adds [packages.redis.io](https://redis.io/docs/latest/operate/oss_and_stack/install/)
as [manifest.md](../../docs/manifest.md#sources) describes. It then stays on that branch: patch releases arrive with
system updates. These packages load the modules for JSON, search, time series and probabilistic types.

| Package manager | Offered | Package | Service | Config file | Tested |
|---|---|---|---|---|---|
| apt | 8.0 to 8.12 on Debian 12 and 13, Ubuntu 22.04 and 24.04; 8.8 to 8.12 on Ubuntu 26.04 | `redis-server` | `redis-server.service` | `/etc/redis/redis.conf` | Debian 12 and 13 on ARM64: 8.10 in full, the others installed and queried; Ubuntu and x86-64 not run |
| dnf | 8.0 to 8.12 on RHEL 8 and 9 and their rebuilds; 8.8 to 8.12 on 10 | `redis` | `redis.service` | `/etc/redis/redis.conf` | Rocky Linux 10 on ARM64: 8.10 in full, 8.8 and 8.12 installed and queried; 8, 9 and x86-64 not run |

The versions are those the source holds for both x86-64 and ARM64 (2026-12-26). `redis-deb.asc` and `redis-rpm.asc` are
the keys Redis has signed with since it revoked its old one in December 2026. The dnf source is made for Rocky Linux;
other rebuilds use the same packages.

## The page

- Service status, start and stop; the log file the config names (`logfile`), or the service's journal without one.
- **Status**: version, memory used, connected clients (`INFO`), and the configured addresses (`CONFIG GET`): the unix
  socket, and each bind address with the port unless TCP is off; optional (`-`) ones are marked, since Redis may not
  have been able to bind them.
- **Settings**: bind addresses, port, memory limit and eviction policy, whether a password is required, all as the
  running server reports them (`CONFIG GET`). The memory limit is shown in `gb`, `mb` or `kb` when it is a whole
  number of them, otherwise in bytes.
- **Memory limit** (limit and eviction policy) and **Access** (bind addresses, port, password) change the running
  server, which then saves its own config file (`CONFIG REWRITE`: comments and the rest of the file kept, by Redis's
  own rules). Nothing restarts. Both ask for confirmation, because both can hurt:
  - A limit below the memory Redis uses makes it evict keys at once, unless the policy is "Reject writes when full".
    Evicted keys are gone; that happens when the limit is applied and cannot be undone.
  - After an access change, connections that are open stay open, but clients must use the new address and password
    from their next connection on.
- How a save goes: every exchange with Redis is one `MULTI` … `EXEC` transaction, so its commands run on one
  connection or not at all, and one reply holds all their results. First Redis rewrites its file with nothing
  changed; if it cannot (permissions, a full disk), the save fails there and nothing is changed. Then the values that
  differ go in one `CONFIG SET`, which Redis applies all together or not at all, followed in the same transaction by
  `CONFIG REWRITE`; every save ends with that rewrite, even when nothing differs, and saving unchanged values changes
  nothing else. The message says what happened:
  - Redis refused a value (an address it cannot bind, a port in use): its own reason, and nothing was changed.
  - The settings were applied but Redis could not write them to its file: the running server has them and the file
    may not. Saving the same settings again finishes it; restarting the service goes back to what the file says.
  - The reply did not arrive whole: the result is unknown, and the message says to check the settings shown after
    reloading. Replies are read strictly; `redis-cli`'s timing lines (`(0.53s)`) are skipped.
- Messages name the config file the server says it runs with (`INFO` `config_file`). The memory form needs one; the
  access form is refused unless it is the main file above, because the page reads that file to find the server again.
- Nothing is kept between saves. The page finds the server at the addresses in the main config file (unix socket,
  then loopback addresses, then the other bind addresses) and, for the access form, also at the address the form
  gives, so that an interrupted port change can be finished. An address that does not answer, cannot be read or is
  another process is skipped and the next one tried; if none works, the message gives the most useful reason. The
  server used must be the process the service runs (`INFO` `process_id` equal to systemd's `MainPID`); another Redis
  on the same port has no settings taken from it and nothing changed.
- It signs in with the password in the config file, then with none, then with the password typed in the access form,
  so an interrupted password change or removal is finished by saving again with the current password typed in. A
  password typed into the form is always sent to Redis, even when it is the current one.
- Refused, with nothing changed: an empty bind list; without a unix socket, a bind list with no loopback address
  (`127.0.0.0/8`, or `::1` however it is written) or wildcard that is not optional (no leading `-`), since this page
  connects through one of them and Redis may skip an optional address it cannot bind; any password change while `aclfile` is set (the password
  lives in the ACL file then); the access form when TCP is off (`port 0`). Those are changed by hand.
- Redis must be running under its service; the message tells apart systemd not answering, the service not running,
  and a running service with no main process systemd can name. Nothing is edited by hand.
- Port 6379/tcp, for the firewall prompt, with the port the server uses now next to it.

## What is read from the config file

Only what is needed to connect, and only read: `unixsocket`, `port`, the `bind` addresses and `requirepass`; also
`logfile` for the log link. Files it `include`s (Fedora's Valkey includes `/etc/valkey/modules/*.conf`) are not read;
when sign-in fails or another process answers, the message says included files may hold the settings. The plugin
stops and says so, rather than guess, when the file cannot be read, is not valid UTF-8, or has a line Redis would not
parse; the settings then have to be changed by hand.

`CONFIG REWRITE` also writes into the file the options the service passes on its command line (`supervised systemd`,
`daemonize no` on Debian), which changes nothing under the service, and, from Redis 7.0, the users as `user` lines.
Redis refuses to start with both `user` lines and an `aclfile`, so remove those lines when moving to an ACL file. The
first rewrites change the file's layout (a blank line before the generated block); after that a save with nothing to
change leaves its bytes as they are.

## Arch

Arch's Valkey package gives root the config file and mounts `/etc` read-only for the service, so Valkey could not save
anything the page changes. On Arch `install` adds two files that make it as on Debian and RHEL: a drop-in for
`valkey.service` that lets it write `/etc/valkey`, and a tmpfiles rule that gives it that directory and keeps other
accounts out (the config file holds the password). `uninstall` removes both and gives the directory back as the package
has it. Where Valkey was already running, saving works once the service has been restarted; until then the page says so.

## Passwords

Every `redis-cli` call takes its commands on stdin (`AUTH`, `CONFIG SET requirepass`), so a password is never on a
command line. Redis writes `requirepass` to its config file in clear text, and the `user default` line with the
password's SHA-256. The file kept its owner and mode through every rewrite on Debian 12 and 13 (`redis:redis` 0640);
other distributions were not checked. An empty password field keeps the current password. A new password while
"Require a password" is off is refused rather than ignored.

## Without server.js

The manifest alone gets the package installed and the service enabled, started and stopped, and the port declared.
The log link, the status and the settings need `server.js`.

## Tests

`tests/e2e/redis.sh` runs every query and action in a systemd container, against Debian's packages or the official
source on Debian and Rocky Linux ([testing.md](../../docs/testing.md)), after a system update, and checks the results,
the config file's bytes and that the server never restarted, including saves cut off between `CONFIG SET` and `CONFIG
REWRITE`, a rewrite failing inside the transaction, replies cut short or interleaved with timing lines, another Redis on
the configured port (readable or not), a service started with another config file, an included file, `aclfile`, `port 0`
and loopback spellings.