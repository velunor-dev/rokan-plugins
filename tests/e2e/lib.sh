# Helpers for the scenario scripts: run plugin calls, keep their output, and assert. Every failed assertion is
# counted and printed; the script ends with `finish`, which exits non-zero if any failed.
set -u
failures=0
section() { printf '\n== %s\n' "$*"; }
pass() { printf 'ok   %s\n' "$*"; }
fail() { printf 'FAIL %s\n' "$*"; failures=$((failures + 1)); }
# call <function> [json-args]: runs the plugin (with $FLAGS before the plugin directory, such as --stop-services);
# sets $out (the JSON reply), $status (the exit status) and $log (the log entries)
call() {
  status=0
  out=$(rokan-plugin run --data /var/lib/rokan-plugin/e2e ${FLAGS-} /plugin "$@" 2>/tmp/call-log) || status=$?
  log=$(cat /tmp/call-log)
  printf '  %s -> [%s] %s\n' "$1" "$status" "$out" | cut -c1-400
  [ -z "$log" ] || printf '%s\n' "$log" | sed 's/^/     log: /'
}
# expect <description> <jq filter on $out that must be true>; $out must be exactly one JSON reply, and the exit status
# must match it: 0 with "ok", non-zero with "error"
expect() {
  if printf '%s' "$out" | jq -e -s --argjson status "$status" \
    "length == 1 and (.[0] | ($2) and (has(\"ok\") == (\$status == 0)))" >/dev/null 2>&1
  then pass "$1"; else fail "$1 ($2; exit $status)"; fi
}
# succeeds <description>: the reply is exactly {"ok": null}, exit status 0
succeeds() { expect "$1" '. == {"ok": null}'; }
# absent <description> <grep arguments>: grep finds nothing; a match or a grep error is a failure
absent() {
  d=$1; shift
  grep -q "$@"
  case $? in 1) pass "$d" ;; 0) fail "$d: found" ;; *) fail "$d: grep failed" ;; esac
}
# present <description> <grep arguments>: grep finds a match; no match or a grep error is a failure
present() {
  d=$1; shift
  grep -q "$@"
  case $? in 0) pass "$d" ;; 1) fail "$d: not found" ;; *) fail "$d: grep failed" ;; esac
}
# same <description> <expected> <actual>
same() {
  if [ "$2" = "$3" ]; then pass "$1"; else fail "$1: expected [$2], got [$3]"; fi
}
# has <description> <fixed text> <text>
has() {
  case "$3" in *"$2"*) pass "$1" ;; *) fail "$1: [$2] not in [$3]" ;; esac
}
finish() {
  printf '\n%s assertion(s) failed\n' "$failures"
  [ "$failures" -eq 0 ]
}
setup() {
  . /etc/os-release
  printf '### %s\n' "$PRETTY_NAME"
  if command -v apt-get >/dev/null; then
    apt-get update -qq
    DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends jq "$@" >/dev/null 2>&1
  elif command -v dnf >/dev/null; then
    dnf install -y -q jq "$@" >/dev/null 2>&1
  else
    pacman -Syu --noconfirm jq "$@" >/dev/null 2>&1
  fi || { echo "installing the test's own tools failed"; exit 2; }
}
