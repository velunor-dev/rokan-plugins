# PostgreSQL plugin scenarios on a Debian systemd container with the stock packages (run through run.sh).
# Covers every query and action, rows that vanish before their action runs, names the page cannot pass back, a
# cluster that must stay stopped, a cluster whose paths contain a space, the dnf install path's refusal to guess, and
# uninstall with and without stopping the managed service (which stops every cluster, a manual one the user started
# included). The server logs every statement, so a password reaching
# it in clear text would show up in the cluster's log file.
. /e2e/lib.sh
setup
PW='first-secret-1'
PW2='second-secret-2'

section "install as the agent does: prepare, packages, install, start the managed service"
call prepare
succeeds "prepare (not exported) is skipped"
DEBIAN_FRONTEND=noninteractive apt-get install -y -qq postgresql >/dev/null 2>&1
call install
succeeds "install leaves Debian's own cluster alone"
systemctl enable --now postgresql.service
ver=$(pg_lsclusters --no-header | awk '{ print $1; exit }')
main="postgresql@$ver-main.service"
LOG=/var/log/postgresql/postgresql-$ver-main.log
su postgres -c "psql -qXc \"ALTER SYSTEM SET log_statement = 'all'\"" && systemctl restart "$main"
same "the main cluster runs" online "$(pg_lsclusters --no-header | awk '$2 == "main" { print $4 }')"

section "services and logs"
call services
expect "postgresql.service is managed, the cluster unit is shown" \
  ".ok == [{\"unit\":\"postgresql.service\",\"managed\":true,\"available\":true},{\"unit\":\"$main\",\"managed\":false,\"available\":true}]"
call logs
expect "the cluster's log file" ".ok == [{\"source\":\"$LOG\",\"available\":true}]"
systemctl stop "$main"
same "a stopped cluster leaves postgresql.service active, hence the cluster units" "active inactive" \
  "$(systemctl is-active postgresql.service) $(systemctl is-active "$main")"
systemctl start "$main"

section "databases and roles"
call queries.databases
expect "postgres is listed" '.ok.rows | map(.name) | index("postgres") != null'
call queries.roles
expect "the postgres role" '.ok.rows | map(select(.name == "postgres" and .superuser and .login)) | length == 1'
call actions.create_role "$(jq -cn --arg pw "$PW" '{name: "app", password: $pw}')"
succeeds "create a role"
same "the server stored a SCRAM verifier, as password_encryption says" "scram-sha-256 t" \
  "$(su postgres -c "psql -tAXc \"SELECT current_setting('password_encryption'), rolpassword LIKE 'SCRAM-SHA-256%' FROM pg_authid WHERE rolname = 'app'\"" | tr '|' ' ')"
same "it logs in with its password over TCP" 1 \
  "$(PGPASSWORD=$PW psql -h 127.0.0.1 -U app -d postgres -tAXc 'SELECT 1' 2>&1)"
call actions.create_role "$(jq -cn --arg pw "$PW" '{name: "app", password: $pw}')"
expect "a second time" '.error.message | contains("role \"app\" already exists")'
call actions.create_database '{"name":"app_db","owner":"app"}'
succeeds "create a database"
call queries.databases
expect "owned by app" '.ok.rows | map(select(.name == "app_db" and .owner == "app")) | length == 1'
call actions.create_database '{"name":"other","owner":"nobody_here"}'
expect "an owner that does not exist" '.error.message | contains("role \"nobody_here\" does not exist")'
call actions.set_password "$(jq -cn --arg pw "$PW2" '{row: "app", password: $pw}')"
succeeds "change a password"
same "the new password works" 1 "$(PGPASSWORD=$PW2 psql -h 127.0.0.1 -U app -d postgres -tAXc 'SELECT 1' 2>&1)"
call actions.drop_role '{"row":"app"}'
expect "a role that owns a database cannot go" '.error.message | contains("cannot be dropped because some objects depend on it")'
call actions.drop_database '{"row":"postgres"}'
expect "postgres is kept" '.error.message | startswith("The postgres database is used for maintenance")'

section "rows that are gone by the time their action runs"
call actions.drop_database '{"row":"gone"}'
expect "drop a database" '.error.kind == "fail" and (.error.message | contains("database \"gone\" does not exist"))'
call actions.drop_role '{"row":"gone"}'
expect "drop a role" '.error.kind == "fail" and (.error.message | contains("role \"gone\" does not exist"))'
call actions.set_password "$(jq -cn --arg pw "$PW2" '{row: "gone", password: $pw}')"
expect "change its password" '.error.kind == "fail" and (.error.message | contains("role \"gone\" does not exist"))'

section "a name the page cannot pass back"
su postgres -c 'psql -qXc "CREATE DATABASE \"has space\""'
call queries.databases
expect "listed and flagged" '(.ok.rows | map(.name) | index("has space")) as $i | $i != null and (.ok.invalid | index($i) != null)'
call actions.drop_database '{"row":"has space"}'
expect "refused before the script runs" '.error.kind == "args"'
su postgres -c 'psql -qXc "DROP DATABASE \"has space\""'

section "clean up"
call actions.drop_database '{"row":"app_db"}'
succeeds "drop the database"
call actions.drop_role '{"row":"app"}'
succeeds "then the role"
statements=$(grep -c 'statement:' "$LOG")
if [ "$statements" -gt 0 ]; then pass "the log holds the statements ($statements)"; else fail "no statement was logged"; fi
absent "no password in $LOG" -aF -e "$PW" -e "$PW2" "$LOG"

section "a manual cluster is never started, a cluster with spaces has no log"
pg_createcluster --start-conf=manual "$ver" manual >/dev/null
mkdir -p '/srv/pg data' && chown postgres:postgres '/srv/pg data'
pg_createcluster -d '/srv/pg data/spaced' "$ver" spaced >/dev/null
systemctl daemon-reload
systemctl restart postgresql.service
call install
succeeds "install again"
same "manual stays down, spaced (auto) starts" "manual down spaced online" \
  "$(pg_lsclusters --no-header | awk '$2 != "main" { printf "%s%s %s", sep, $2, $4; sep = " " }')"
call services
expect "both cluster units are shown, not managed" \
  "[.ok[] | select(.managed | not) | .unit] == [\"$main\",\"postgresql@$ver-manual.service\",\"postgresql@$ver-spaced.service\"]"
call queries.logs
expect "the spaced cluster's log is left empty" '([.ok.rows[] | .source] | map(. == null)) == [false, false, true] and .ok.invalid == [2]'
call logs
expect "and shown as unavailable" '[.ok[] | .available] | .[0] and (.[2] | not) and length == 3'

section "uninstall leaves the service and clusters alone unless asked"
call uninstall
succeeds "uninstall"
same "postgresql.service and main still run, manual still down" "active online down" \
  "$(systemctl is-active postgresql.service) $(pg_lsclusters --no-header | awk '$2 == "main" { m = $4 } $2 == "manual" { d = $4 } END { print m, d }')"
pg_ctlcluster "$ver" manual start
same "the user starts the manual cluster" online "$(pg_lsclusters --no-header | awk '$2 == "manual" { print $4 }')"
FLAGS=--stop-services call uninstall
succeeds "uninstall --stop-services"
same "logs" "Stopped and disabled postgresql.service." "$log"
same "stopped and disabled when asked" "inactive disabled" \
  "$(systemctl is-active postgresql.service) $(systemctl is-enabled postgresql.service)"
# systemctl returns once postgresql.service has stopped; the clusters, ordered before it, stop just after.
for _ in 1 2 3 4 5 6 7 8 9 10; do pg_lsclusters --no-header | grep -q online || break; sleep 1; done
same "which stops every cluster, the manual one too" "down down down" \
  "$(pg_lsclusters --no-header | awk '{ printf "%s%s", sep, $4; sep = " " }')"

section "dnf hosts: an unreadable PG_VERSION is not initialised over"
mkdir -p /var/lib/pgsql/data
printf '1\377\n' > /var/lib/pgsql/data/PG_VERSION
ctx='{"id":"postgresql","version":"1.0.0","package_dir":"/plugin","data_dir":"/tmp","package_manager":"dnf","distro":"fedora","distro_version":"41","arch":"aarch64","old_version":null}'
out=$(printf '{"dir":"/plugin","function":"install","ctx":%s,"args":null,"seconds":30}' "$ctx" | (cd /tmp && rokan-plugin __js) | tail -n 1)
printf '  install as on dnf -> %s\n' "$out"
# The engine protocol has no exit status; its last line is the reply.
if printf '%s' "$out" | jq -e '.error.kind == "fail" and (.error.message | startswith("Cannot tell whether a database cluster already exists in /var/lib/pgsql/data (rokan.read: /var/lib/pgsql/data/PG_VERSION: not valid UTF-8"))' >/dev/null; then pass "stops and says why"; else fail "stops and says why"; fi

finish
