# Helpers for the scenario scripts: run plugin calls, keep their output, and assert. Every failed assertion is
# counted and printed; the script ends with `finish`, which exits non-zero if any failed.
set -u
failures=0
SOURCE=${SOURCE-}
section() { printf '\n== %s\n' "$*"; }
pass() { printf 'ok   %s\n' "$*"; }
fail() { printf 'FAIL %s\n' "$*"; failures=$((failures + 1)); }
# call <function> [json-args]: runs the plugin (with $FLAGS before the plugin directory, such as --stop-services, and
# the version $SOURCE of its official source, if any);
# sets $out (the JSON reply), $status (the exit status) and $log (the log entries)
call() {
  status=0
  out=$(rokan-plugin run --data /var/lib/rokan-plugin/e2e ${SOURCE:+--source-version "$SOURCE"} ${FLAGS-} /plugin "$@" 2>/tmp/call-log) || status=$?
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
    DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends jq ca-certificates "$@" >/dev/null 2>&1
  elif command -v dnf >/dev/null; then
    dnf install -y -q jq "$@" >/dev/null 2>&1
  else
    pacman -Syu --noconfirm jq "$@" >/dev/null 2>&1
  fi || { echo "installing the test's own tools failed"; exit 2; }
}

# quietly <command>: its output is shown only when it fails, which ends the script
quietly() { "$@" >/tmp/quietly 2>&1 || { tail -n 20 /tmp/quietly; echo "failed: $*"; exit 2; }; }
# install_packages: the manifest's packages, with the agent's command. With $SOURCE, first the files of the plugin's
# official source as docs/manifest.md describes them, and then the packages of that source.
install_packages() {
  . /etc/os-release
  if command -v apt-get >/dev/null; then manager=apt release=$VERSION_CODENAME; else manager=dnf release=${VERSION_ID%%.*}; fi
  manifest=$(rokan-plugin manifest /plugin)
  if [ -z "$SOURCE" ]; then
    packages=$(printf '%s' "$manifest" | jq -r --arg m "$manager" '.packages[$m][]')
  else
    source=$(printf '%s' "$manifest" | jq --arg m "$manager" --arg v "$SOURCE" --arg r "$release" '
      .id as $id | .sources[] | select(.manager == $m and (.releases[$r] // [] | index($v))) | del(.releases)
      | walk(if type == "string" then gsub("[{]version[}]"; $v) | gsub("[{]release[}]"; $r) else . end) + {id: $id}')
    [ -n "$source" ] || { echo "the plugin offers no version $SOURCE for $manager on $release"; exit 2; }
    packages=$(field '.packages[]')
    "add_source_$manager"
  fi
  if [ "$manager" = apt ]; then
    quietly env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-remove -o APT::Cmd::Pattern-Only=true $packages
  else
    quietly dnf install -y --setopt=install_weak_deps=False $packages
  fi
  [ -z "$SOURCE" ] || from_source "installed"
}
field() { printf '%s' "$source" | jq -r "$1"; }
add_source_apt() {
  key=/usr/share/keyrings/rokan-$(field .id).asc list=/etc/apt/sources.list.d/rokan-$(field .id).list
  origin=$(field '.url | split("/")[2]')
  cp "/plugin/$(field .key)" "$key"
  field '"Package: *\nPin: origin \(.url | split("/")[2])\nPin-Priority: 1\n\nPackage: \(.take | join(" "))\nPin: \(
    if .pin then "version \(.pin)" else "origin \(.url | split("/")[2])" end)\nPin-Priority: 900"' \
    > "/etc/apt/preferences.d/rokan-$(field .id)"
  echo "deb [signed-by=$key] $(field '"\(.url) \(.suite) \(.component)"')" > "$list"
  quietly apt-get update -o Dir::Etc::sourcelist="$list" -o Dir::Etc::sourceparts=- -o APT::Get::List-Cleanup=0 --error-on=any
}
add_source_dnf() {
  repo=rokan-$(field .id) key=/etc/pki/rpm-gpg/RPM-GPG-KEY-rokan-$(field .id)
  cp "/plugin/$(field .key)" "$key"
  field '"[rokan-\(.id)]\nname=\(.id)\nbaseurl=\(.url)\nenabled=1\npriority=1\ngpgcheck=1\nrepo_gpgcheck=\(
    if .signed_metadata then 1 else 0 end)\ngpgkey=file://'"$key"'\nmodule_hotfixes=true\nincludepkgs=\(.take | join(" "))"' \
    > "/etc/yum.repos.d/$repo.repo"
  quietly dnf -y makecache --repo "$repo"
}
# source_packages: name and version (without the epoch) of every installed package that came from the official source
source_packages() {
  if [ "$manager" = apt ]; then
    /usr/lib/apt/apt-helper cat-file /var/lib/apt/lists/"$origin"_*_Packages* \
      | awk '/^Package: /{ p = $2 } /^Version: /{ print p, $2 }' | sort -u > /tmp/offered
    dpkg-query -W -f '${db:Status-Status} ${Package} ${Version}\n' | sed -n 's/^installed //p' | sort -u \
      | comm -12 - /tmp/offered | sed 's/ [0-9]*:/ /'
  else
    dnf -q repoquery --installed --qf '%{from_repo} %{name} %{version}\n' | sed -n "s/^$repo //p"
  fi
}
# from_source <when>: the packages are of the chosen version and from the source, and so is nothing outside `take`
from_source() {
  got=$(source_packages)
  printf '%s\n' "$got" | sed 's/^/  from the source: /'
  for p in $packages; do
    case "$(printf '%s\n' "$got" | sed -n "s/^$p //p")" in
      "$SOURCE".*) pass "$1: $p is $SOURCE" ;;
      *) fail "$1: $p is not $SOURCE from the source" ;;
    esac
  done
  others=$(printf '%s\n' "$got" | while read -r name version; do
    taken=
    set -f
    for pattern in $(field '.take[]'); do
      case "$name" in $pattern) taken=1 ;; esac
      case "$name-$version" in $pattern) taken=1 ;; esac
    done
    [ -n "$taken" ] || echo "$name"
  done)
  same "$1: nothing outside take" "" "$others"
}
# system_update: an ordinary update of the whole system, which must leave the chosen version alone
system_update() {
  if [ "$manager" = apt ]; then
    quietly apt-get update --error-on=any
    quietly env DEBIAN_FRONTEND=noninteractive apt-get dist-upgrade -y
  else
    quietly dnf upgrade -y --refresh
  fi
  [ -z "$SOURCE" ] || from_source "after a system update"
}
