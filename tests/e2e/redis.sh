# Redis plugin scenarios in a systemd container (run through run.sh): Debian with the distribution's packages, Debian or
# Rocky Linux with a version from the official source. Rocky Linux's own package is Valkey, which these do not cover.
# The server is kept in memory only (save "", appendonly no), so a restart would lose the key written at the start:
# its presence and the unchanged run_id prove that no save restarted anything. redis-cli is wrapped to record its
# arguments (no password may appear there) and the commands it is given (first two words). Switches, each a file:
# /tmp/interrupt: a change goes through without its CONFIG REWRITE and the plugin's engine is killed, so the server
#   runs settings its file does not have;
# /tmp/norewrite: during a change /etc/redis is not writable, so CONFIG REWRITE fails inside the transaction;
# /tmp/timing: a "(0.53s)" line follows every line of output, as redis-cli prints after slow commands;
# /tmp/truncate: when the input matches the grep pattern in it, only the first three lines of output arrive.
. /e2e/lib.sh
setup
CONF=/etc/redis/redis.conf
PW='s3crét pw "q"'
PW2='other-secret'
port=6379 auth=""

rc() {
  if [ -n "$auth" ]; then
    printf '%s\n' "$auth" | /usr/bin/redis-cli -p "$port" --askpass "$@" 2>/dev/null | tr -d '\r'
  else
    /usr/bin/redis-cli -p "$port" "$@" </dev/null 2>/dev/null | tr -d '\r'
  fi
}
runid() { rc INFO server | sed -n 's/^run_id://p'; }
state() { for k in bind port maxmemory maxmemory-policy requirepass; do rc CONFIG GET "$k" | tail -n 1; done | sha256sum | cut -c1-16; }
conf() { sha256sum "$CONF" | cut -c1-16; }
key() { rc GET probe; }
restart() { systemctl reset-failed "$UNIT"; systemctl restart "$UNIT"; sleep 1; }
memory() { jq -cn --arg mem "$1" --arg policy "$2" '{max_memory: $mem, max_memory_policy: $policy}'; }
access() {
  jq -cn --arg bind "$1" --argjson port "$2" --argjson req "$3" --arg pw "${4-}" \
    '{bind: $bind, port: $port, password_required: $req, password: $pw}'
}
# untouched <what>: the running settings, the file's bytes and the server are what they were before
untouched() {
  same "$1: running values" "$state_before" "$(state)"
  same "$1: config file bytes" "$conf_before" "$(conf)"
  same "$1: run_id" "$run0" "$(runid)"
}
# plain_save <description> <action> <args>: succeeds without CONFIG SET, only rewriting the file (which may change
# its bytes, as after a change or an interruption); the same save again leaves the bytes as they are
plain_save() {
  : > /tmp/cli-cmds
  call "actions.$2" "$3"
  succeeds "$1"
  same "$1: logs" "Nothing differs from the running server; saved its settings to $CONF." "$log"
  absent "$1: no CONFIG SET" '"SET"' /tmp/cli-cmds
  conf_before=$(conf)
  call "actions.$2" "$3"
  succeeds "$1, again"
  same "$1, again: config file bytes" "$conf_before" "$(conf)"
}

section "install as the agent does: prepare, packages, install, start"
call prepare
succeeds "prepare (not exported) is skipped"
install_packages
[ -e "$CONF" ] || { echo "these scenarios need Redis; this package is another server"; exit 2; }
if [ "$manager" = apt ]; then UNIT=redis-server.service; else UNIT=redis.service; fi
stat -c %a /etc/redis > /tmp/dir-mode
call install
succeeds "install (which changes something on Arch only)"
systemctl enable --now "$UNIT"
system_update
cat > /usr/local/bin/redis-cli <<'EOF'
#!/bin/sh
printf '%s\n' "$*" >> /tmp/cli-argv
input=$(cat; echo .)
input=${input%.}
printf '%s' "$input" | sed -n 's/^AUTH .*/AUTH/p; s/^\("[A-Z]*" "[A-Z]*"\).*/\1/p' >> /tmp/cli-cmds
change=$(printf '%s' "$input" | grep -c '^"CONFIG" "SET"')
if [ -e /tmp/interrupt ] && [ "$change" -gt 0 ]; then
  printf '%s' "$input" | grep -v '^"CONFIG" "REWRITE"' | /usr/bin/redis-cli "$@" >/dev/null
  kill -9 "$PPID"
  exit 1
fi
if [ -e /tmp/norewrite ] && [ "$change" -gt 0 ]; then chown root:root /etc/redis; chmod 0755 /etc/redis; fi
if [ -e /tmp/truncate ] && printf '%s' "$input" | grep -qf /tmp/truncate; then
  printf '%s' "$input" | /usr/bin/redis-cli "$@" | head -n 3
elif [ -e /tmp/timing ]; then
  printf '%s' "$input" | /usr/bin/redis-cli "$@" | sed 'a (0.53s)'
else
  printf '%s' "$input" | /usr/bin/redis-cli "$@"
fi
if [ -e /tmp/norewrite ]; then chown redis:redis /etc/redis; chmod "$(cat /tmp/dir-mode)" /etc/redis; fi
EOF
chmod 755 /usr/local/bin/redis-cli
printf 'save ""\n' >> "$CONF"
restart
same "memory only" "$(printf 'save\n\nappendonly\nno')" "$(rc CONFIG GET save; rc CONFIG GET appendonly)"
rc SET probe kept >/dev/null
run0=$(runid)
same "key written" kept "$(key)"

section "queries read the running server"
[ -z "$SOURCE" ] || has "the server runs the chosen version" "redis_version:$SOURCE." "$(rc INFO server)"
call queries.settings
expect "settings" '.ok.rows == [{"bind":"127.0.0.1 -::1","port":6379,"max_memory":"0","max_memory_policy":"noeviction","password_required":false}]'
call queries.status
expect "status: configured addresses" '(.ok.rows[0].version | test("^[78]\\.")) and .ok.rows[0].address == "127.0.0.1:6379, [::1]:6379 (optional)" and .ok.rows[0].clients >= 1'
call queries.logs
expect "log file from the config" '.ok.rows == [{"source":"/var/log/redis/redis-server.log"}]'
call services
expect "the fixed unit is managed" ".ok == [{\"unit\":\"$UNIT\",\"managed\":true,\"available\":true}]"
call logs
expect "the log file is available" '.ok == [{"source":"/var/log/redis/redis-server.log","available":true}]'

section "forms refused before anything is sent"
conf_before=$(conf) state_before=$(state)
call actions.access "$(access '127.0.0.1 -::1' 6379 true '')"
expect "a required password needs one" '.error.message == "Enter a password to require one."'
call actions.access "$(access '127.0.0.1 -::1' 6379 false 'abcdefgh')"
expect "a password with the requirement off is contradictory" '.error.message | startswith("A new password was entered but")'
call actions.access "$(access '   ' 6379 false '')"
expect "an empty bind list" '.error.message == "Enter at least one bind address, such as 127.0.0.1."'
KEEP='Keep 127.0.0.1 among the bind addresses, without a leading \"-\", so that this page can still reach the server.'
call actions.access "$(access '10.99.99.99' 6379 false '')"
expect "no loopback address and no socket" ".error.message == \"$KEEP\""
call actions.access "$(access '-::1' 6379 false '')"
expect "an optional ::1 is not enough" ".error.message == \"$KEEP\""
call actions.access "$(access '-127.0.0.1 10.99.99.99' 6379 false '')"
expect "nor an optional 127.0.0.1" ".error.message == \"$KEEP\""
call actions.access "$(access '127.000.0.1' 6379 false '')"
expect "nor a spelling that is no address" ".error.message == \"$KEEP\""
call actions.memory "$(memory 1constructor noeviction)"
expect "inherited property names are not units" '.error.message | startswith("Not a memory size: 1constructor")'
call actions.memory "$(memory 18446744073709551616 noeviction)"
expect "sizes past 2^64-1 bytes are refused" '.error.message | startswith("Not a memory size")'
untouched "refused forms"

section "a save with nothing to change only rewrites, and from the second on not even the file's bytes change"
plain_save "unchanged memory save" memory "$(memory 0 noeviction)"
plain_save "unchanged access save" access "$(access '127.0.0.1 -::1' 6379 false '')"
plain_save "the same values written differently" access "$(access ' 127.0.0.1   -::1 ' 6379 false '')"
same "run_id" "$run0" "$(runid)"
same "key" kept "$(key)"

section "Redis cannot write its file: the check before any change fails, nothing changes"
conf_before=$(conf) state_before=$(state)
chown root:root /etc/redis
chmod 0755 /etc/redis
call actions.memory "$(memory 1gb allkeys-lru)"
expect "fails before changing" '.error.message | test("^Redis cannot write /etc/redis/redis.conf \\(ERR Rewriting config file: Permission denied\\), so nothing was changed.$")'
untouched "unwritable file"
chown redis:redis /etc/redis
chmod "$(cat /tmp/dir-mode)" /etc/redis

section "memory limit and policy change at runtime and are saved"
call actions.memory "$(memory 1gb allkeys-lru)"
succeeds "succeeds"
same "logs" "$(printf 'Redis now runs with the new maxmemory, maxmemory-policy.\nSaved them to %s.' "$CONF")" "$log"
same "CONFIG GET" "$(printf 'maxmemory\n1073741824\nmaxmemory-policy\nallkeys-lru')" "$(rc CONFIG GET maxmemory; rc CONFIG GET maxmemory-policy)"
same "saved to the file" "$(printf 'maxmemory 1gb\nmaxmemory-policy allkeys-lru')" "$(grep -E '^maxmemory(-policy)? ' "$CONF" | sort)"
call queries.settings
expect "settings" '.ok.rows[0].max_memory == "1gb" and .ok.rows[0].max_memory_policy == "allkeys-lru"'
plain_save "the same limit in bytes" memory "$(memory 1073741824 allkeys-lru)"
call actions.memory "$(memory 3000000000 allkeys-lru)"
succeeds "a size that is no whole unit"
call queries.settings
expect "a size that is no whole unit shows in bytes" '.ok.rows[0].max_memory == "3000000000"'
same "run_id" "$run0" "$(runid)"
same "key" kept "$(key)"

section "lowering the limit below what is used evicts at once (the confirm text says so)"
for i in $(seq 1 300); do printf 'SET fill:%s %s EX 3600\n' "$i" "$(head -c 10000 /dev/zero | tr '\0' x)"; done \
  | /usr/bin/redis-cli -p "$port" >/dev/null
used=$(rc INFO memory | sed -n 's/^used_memory://p')
keys_before=$(rc DBSIZE)
limit=$(( (used - 1500000) / 1024 ))kb
call actions.memory "$(memory "$limit" volatile-lru)"
succeeds "lowering to $limit with $used bytes used"
keys_after=$(rc DBSIZE)
if [ "$keys_after" -lt "$keys_before" ]; then pass "keys were evicted ($keys_before -> $keys_after)"; else fail "no eviction ($keys_before -> $keys_after)"; fi
same "the key without expiry stays under volatile-lru" kept "$(key)"
call actions.memory "$(memory 1gb allkeys-lru)"
succeeds "raised again"
same "run_id" "$run0" "$(runid)"

section "a value the server refuses changes nothing"
conf_before=$(conf) state_before=$(state)
call actions.access "$(access '127.0.0.1 10.99.99.99' 6380 false '')"
expect "fails with the server's own reason" '.error.kind == "fail" and (.error.message | startswith("Redis refused the new settings: ERR CONFIG SET failed")) and (.error.message | contains("bind")) and (.error.message | endswith("Nothing was changed."))'
untouched "refused bind (port 6380 not applied either)"

section "loopback recognised however it is written"
call actions.access "$(access '0:0:0:0:0:0:0:1' 6379 false '')"
succeeds "the full spelling of ::1"
same "Redis listens there" PONG "$(/usr/bin/redis-cli -h ::1 -p 6379 PING)"
call queries.settings
expect "found again through it" '.ok.rows[0].bind == "0:0:0:0:0:0:0:1"'
call actions.access "$(access '127.0.0.1 -::1' 6379 false '')"
succeeds "back"
same "run_id" "$run0" "$(runid)"

section "redis-cli's timing lines and replies cut short"
touch /tmp/timing
call queries.settings
expect "timing lines are skipped by queries" '.ok.rows[0].port == 6379'
call actions.memory "$(memory 1gb allkeys-lru)"
succeeds "and by saves"
rm /tmp/timing
printf '"INFO"\n' > /tmp/truncate
call queries.settings
expect "a read cut short is not a wrong password" '.error.message | test("^The settings of the Redis answering at 127.0.0.1:6379 \\(the reply ended early\\), \\[::1\\]:6379 \\(the reply ended early\\) could not be read; nothing was changed.$")'
printf '"CONFIG" "SET"\n' > /tmp/truncate
call actions.memory "$(memory 2gb allkeys-lru)"
expect "a save whose reply is cut short is unknown" '.error.message | test("^The result is unknown \\(the reply ended early\\): check the settings shown after reloading, and save again if they are not what you asked for.$")'
rm /tmp/truncate
call queries.settings
expect "it did apply" '.ok.rows[0].max_memory == "2gb"'
plain_save "and a plain save finishes it" memory "$(memory 2gb allkeys-lru)"
same "saved" "maxmemory 2gb" "$(grep '^maxmemory ' "$CONF")"

section "CONFIG REWRITE fails inside the transaction: the message says the file may not have the new settings"
touch /tmp/norewrite
call actions.memory "$(memory 1gb allkeys-lru)"
rm /tmp/norewrite
expect "applied but not saved" '.error.message == "Redis runs the new settings that /etc/redis/redis.conf may not have: writing them failed (ERR Rewriting config file: Permission denied). Save the same settings again to finish, or restart the service to go back to the settings in the file."'
same "running" 1073741824 "$(rc CONFIG GET maxmemory | tail -n 1)"
same "file" "maxmemory 2gb" "$(grep '^maxmemory ' "$CONF")"
plain_save "a plain save finishes it" memory "$(memory 1gb allkeys-lru)"
same "saved" "maxmemory 1gb" "$(grep '^maxmemory ' "$CONF")"
same "run_id" "$run0" "$(runid)"

section "port, bind and a password change at runtime and are saved; open connections stay"
call actions.access "$(access '127.0.0.1' 6380 true "$PW")"
succeeds "succeeds"
same "logs" "$(printf 'Redis now runs with the new bind, port, requirepass.\nSaved them to %s.' "$CONF")" "$log"
port=6380
same "without the password" "NOAUTH Authentication required." "$(rc GET probe)"
auth=$PW
same "with the password" kept "$(key)"
same "run_id" "$run0" "$(runid)"
same "saved to the file" "$(printf 'bind 127.0.0.1\nport 6380\nrequirepass "s3cr\\xc3\\xa9t pw \\"q\\""')" \
  "$(grep -E '^(bind|port|requirepass) ' "$CONF" | sort)"
call queries.settings
expect "settings sign in with the password from the file" '.ok.rows == [{"bind":"127.0.0.1","port":6380,"max_memory":"1gb","max_memory_policy":"allkeys-lru","password_required":true}]'
call queries.status
expect "status too" '.ok.rows[0].address == "127.0.0.1:6380"'
plain_save "an empty password keeps the current one" access "$(access '127.0.0.1' 6380 true '')"
conf_before=$(conf)
: > /tmp/cli-cmds
call actions.access "$(access '127.0.0.1' 6380 true "$PW")"
succeeds "the same password typed again"
same "logs" "$(printf 'Redis now runs with the new requirepass.\nSaved them to %s.' "$CONF")" "$log"
present "is sent again" '"SET"' /tmp/cli-cmds

section "a port change interrupted between CONFIG SET and CONFIG REWRITE; a plain save finishes it"
conf_before=$(conf)
touch /tmp/interrupt
call actions.access "$(access '127.0.0.1' 6381 true '')"
rm /tmp/interrupt
expect "the engine was killed" '.error.message | test("killed by signal 9")'
port=6381
same "the server runs the new port" 6381 "$(rc CONFIG GET port | tail -n 1)"
same "the file still has the old one" "$conf_before" "$(conf)"
call queries.settings
expect "queries cannot reach it at the file's port and say why" '.error.message | test("does not answer at 127.0.0.1:6380 .*If a change of port or bind addresses was interrupted, save the access settings again with the new ones to finish it.$")'
plain_save "the same form again" access "$(access '127.0.0.1' 6381 true '')"
same "the file has the new port" "port 6381" "$(grep '^port ' "$CONF")"
call queries.settings
expect "queries work again" '.ok.rows[0].port == 6381'
same "run_id" "$run0" "$(runid)"
same "key" kept "$(key)"

section "a password change interrupted the same way; saving with the new password finishes it"
conf_before=$(conf)
touch /tmp/interrupt
call actions.access "$(access '127.0.0.1' 6381 true "$PW2")"
rm /tmp/interrupt
expect "the engine was killed" '.error.message | test("killed by signal 9")'
auth=$PW2
same "the server has the new password" kept "$(key)"
same "the file the old one" "$conf_before" "$(conf)"
call queries.settings
expect "queries explain" '.error.message == "Redis refused every password tried (the one in /etc/redis/redis.conf, none). If a password change was interrupted, it may not have been saved: type the current password in the access settings and save to finish it."'
call actions.access "$(access '127.0.0.1' 6381 true '')"
expect "a save without it cannot sign in" '.error.message | startswith("Redis refused every password tried")'
call actions.access "$(access '127.0.0.1' 6381 true "$PW2")"
succeeds "a save with it"
same "saved" "requirepass \"$PW2\"" "$(grep '^requirepass ' "$CONF")"
call queries.settings
expect "queries work again" '.ok.rows[0].password_required == true'
same "run_id" "$run0" "$(runid)"

section "a password removal interrupted; queries still work and a plain save finishes it"
touch /tmp/interrupt
call actions.access "$(access '127.0.0.1' 6381 false '')"
rm /tmp/interrupt
expect "the engine was killed" '.error.message | test("killed by signal 9")'
same "the file still has the password" "requirepass \"$PW2\"" "$(grep '^requirepass ' "$CONF")"
auth=""
same "the server has no password" kept "$(key)"
call queries.settings
expect "queries sign in without one" '.ok.rows[0].password_required == false'
plain_save "the same form again" access "$(access '127.0.0.1' 6381 false '')"
same "the file has no password" "" "$(grep '^requirepass ' "$CONF")"
same "run_id" "$run0" "$(runid)"

section "another Redis on the file's port: never read or changed"
touch /tmp/interrupt
call actions.access "$(access '127.0.0.1' 6382 false '')"
rm /tmp/interrupt
expect "the engine was killed" '.error.message | test("killed by signal 9")'
same "the file still has the old port" "port 6381" "$(grep '^port ' "$CONF")"
/usr/bin/redis-server --port 6381 --bind 127.0.0.1 --save '' --daemonize yes --pidfile /tmp/other.pid --logfile /tmp/other.log
sleep 1
other=$(cat /tmp/other.pid)
port=6382
call queries.settings
expect "queries refuse it" ".error.message == \"The Redis answering at 127.0.0.1:6381 (process $other) is not the one $UNIT runs (process $(systemctl show -p MainPID --value "$UNIT")); no settings were taken from it and nothing was changed.\""
call actions.memory "$(memory 2gb allkeys-lru)"
expect "so does a save" '.error.message | startswith("The Redis answering at 127.0.0.1:6381")'
same "the other one's limit" 0 "$(/usr/bin/redis-cli -p 6381 CONFIG GET maxmemory | tail -n 1)"
kill "$other"
sleep 1
/usr/bin/redis-server --port 6381 --bind 127.0.0.1 --save '' --daemonize yes --pidfile /tmp/other.pid --logfile /tmp/other.log --rename-command CONFIG ''
sleep 1
other=$(cat /tmp/other.pid)
call queries.settings
expect "one whose settings cannot be read is skipped with its reason" '.error.message | test("^The settings of the Redis answering at 127.0.0.1:6381 \\(ERR unknown command .*\\) could not be read; nothing was changed.$")'
call actions.access "$(access '127.0.0.1' 6382 false '')"
succeeds "the access form's address reaches the managed one"
same "the file has its port" "port 6382" "$(grep '^port ' "$CONF")"
same "the other one still answers on its port" PONG "$(/usr/bin/redis-cli -p 6381 PING)"
systemctl stop "$UNIT"
sed -i 's/^port .*/port 6381/' "$CONF"
call queries.settings
expect "managed one stopped: refused" ".error.message == \"Redis is not running ($UNIT is inactive). Start it with the service's Start button.\""
call actions.memory "$(memory 2gb allkeys-lru)"
expect "managed one stopped: a save too" '.error.message | startswith("Redis is not running")'
same "the other one's memory limit" 'maxmemory:0' "$(/usr/bin/redis-cli -p 6381 INFO memory | tr -d '\r' | grep '^maxmemory:')"
kill "$other"
sed -i 's/^port .*/port 6382/' "$CONF"
systemctl start "$UNIT"
sleep 1
rc SET probe kept >/dev/null
run0=$(runid)

section "aclfile set: a password change is refused, other settings still save"
has "CONFIG REWRITE has written the users into the file" "user default on nopass " "$(grep '^user ' "$CONF")"
grep '^user ' "$CONF" > /etc/redis/users.acl
chown redis:redis /etc/redis/users.acl
sed -i '/^user /d' "$CONF"
printf 'aclfile /etc/redis/users.acl\n' >> "$CONF"
restart
run0=$(runid)
conf_before=$(conf) state_before=$(state)
call actions.access "$(access '127.0.0.1' 6382 true "$PW")"
expect "refused" '.error.message == "Redis takes its users and passwords from /etc/redis/users.acl (aclfile), where requirepass does not last; change the password there by hand."'
untouched "aclfile"
call actions.memory "$(memory 1gb allkeys-lru)"
succeeds "memory still saves"

section "TCP off (port 0): reached through the socket, the access form refused"
sed -i 's/^port .*/port 0/' "$CONF"
printf 'unixsocket /run/redis/redis-server.sock\nunixsocketperm 700\n' >> "$CONF"
restart
call queries.settings
expect "settings through the socket" '.ok.rows[0].port == 0'
call queries.status
expect "status shows the socket, not TCP addresses" '.ok.rows[0].address == "/run/redis/redis-server.sock"'
call actions.access "$(access '127.0.0.1' 6382 false '')"
expect "the access form is refused" '.error.message | startswith("Redis has TCP turned off (port 0)")'
call actions.memory "$(memory 512mb allkeys-lru)"
succeeds "memory saves through the socket"
same "saved" "maxmemory 512mb" "$(grep '^maxmemory ' "$CONF")"
sed -i -e 's/^port .*/port 6382/' -e '/^unixsocket/d' -e '/^aclfile/d' "$CONF"
restart
rc SET probe kept >/dev/null
run0=$(runid)

section "included files are not read; a failure says they may hold the settings"
: > /etc/redis/extra.conf
printf 'include /etc/redis/extra.conf\n' >> "$CONF"
call queries.settings
expect "an include alone changes nothing" '.ok.rows[0].port == 6382'
printf 'requirepass in-the-included-file\n' > /etc/redis/extra.conf
restart
call queries.settings
expect "a password set there" '.error.message | endswith("/etc/redis/redis.conf includes other files, which may hold the settings that reach it.")'
sed -i '$d' "$CONF"
restart
rc SET probe kept >/dev/null
run0=$(runid)

section "a service started with another config file: memory saves there, access is refused"
cp -p "$CONF" /etc/redis/custom.conf
mkdir -p "/etc/systemd/system/$UNIT.d"
printf '[Service]\nExecStart=\nExecStart=/usr/bin/redis-server /etc/redis/custom.conf --supervised systemd --daemonize no\n' \
  > "/etc/systemd/system/$UNIT.d/custom.conf"
systemctl daemon-reload
restart
conf_before=$(conf)
call actions.memory "$(memory 256mb allkeys-lru)"
succeeds "memory"
same "logs name the real file" "$(printf 'Redis now runs with the new maxmemory.\nSaved them to /etc/redis/custom.conf.')" "$log"
same "saved there" "maxmemory 256mb" "$(grep '^maxmemory ' /etc/redis/custom.conf)"
same "not in the file the plugin reads" "$conf_before" "$(conf)"
call actions.access "$(access '127.0.0.1' 6383 false '')"
expect "access refused" '.error.message == "Redis runs with /etc/redis/custom.conf, not /etc/redis/redis.conf, where this page looks for its address and password, so after an access change the page could not find it again. Change access settings by hand."'
rm -r "/etc/systemd/system/$UNIT.d" /etc/redis/custom.conf
systemctl daemon-reload
restart
rc SET probe kept >/dev/null
run0=$(runid)

section "files the plugin cannot read safely are not guessed at"
printf '# \377\n' >> "$CONF"
call actions.memory "$(memory 1gb allkeys-lru)"
expect "bytes that are not UTF-8" '.error.message == "/etc/redis/redis.conf is not valid UTF-8, so the address and password to connect with cannot be read from it. Change the settings by hand."'
sed -i '$d' "$CONF"

section "back to the defaults; the last save restarted nothing"
call actions.access "$(access '127.0.0.1 -::1' 6379 false '')"
succeeds "access"
port=6379
call actions.memory "$(memory 0 noeviction)"
succeeds "memory"
same "run_id after the last save" "$run0" "$(runid)"
same "key" kept "$(key)"
call queries.settings
expect "settings" '.ok.rows == [{"bind":"127.0.0.1 -::1","port":6379,"max_memory":"0","max_memory_policy":"noeviction","password_required":false}]'

section "no password on any redis-cli command line; nothing kept between calls"
absent "no password in redis-cli argv ($(wc -l </tmp/cli-argv) calls)" -aF -e 's3cr' -e "$PW2" /tmp/cli-argv
same "the data directory is empty" "" "$(ls -A /var/lib/rokan-plugin/e2e)"

section "uninstall leaves the service alone unless asked"
call uninstall
succeeds "uninstall"
same "still running" active "$(systemctl is-active "$UNIT")"
FLAGS=--stop-services call uninstall
succeeds "uninstall --stop-services"
same "logs" "Stopped and disabled $UNIT." "$log"
same "stopped" inactive "$(systemctl is-active "$UNIT")"
same "disabled" disabled "$(systemctl is-enabled "$UNIT")"

finish
