#!/bin/sh
# Runs one plugin's scenario script in a throwaway systemd container and removes the container afterwards.
# usage: tests/e2e/run.sh <image> <plugin> <rokan-plugin static binary for the container>
# <image> is a Debian image with systemd as built in docs/testing.md. The plugin directory is mounted read-only at
# /plugin, the binary as /usr/local/bin/rokan-plugin, tests/e2e at /e2e; the script is tests/e2e/<plugin>.sh and the
# exit status is its own (0 only when every assertion held).
set -eu
image=$1 plugin=$2 binary=$3
here=$(cd "$(dirname "$0")" && pwd)
repo=$(dirname "$(dirname "$here")")
name="rokan-e2e-$plugin-$$"
docker run -d --name "$name" --privileged --cgroupns=host --tmpfs /run --tmpfs /tmp \
  -v "$repo/plugins/$plugin:/plugin:ro" -v "$here:/e2e:ro" -v "$binary:/usr/local/bin/rokan-plugin:ro" \
  "$image" >/dev/null
trap 'docker rm -fv "$name" >/dev/null' EXIT
sleep 2
docker exec "$name" sh /e2e/"$plugin".sh
