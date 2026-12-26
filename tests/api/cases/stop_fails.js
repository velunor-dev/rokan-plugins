// Uninstall with the managed services to be stopped, where stopping the second of three fails: uninstall ends with
// that error, the script's uninstall does not run, the third is never asked, and the first stays stopped and disabled
// (nothing is rolled back). prepare (as root, in a disposable environment) puts a stand-in systemctl first on PATH,
// refusing to replace an existing one; it records each call in the data directory and fails for the -b unit.
// actions.run reports the record and removes the stand-in.
const FAKE = "/usr/local/sbin/systemctl";

/** @param {string} record */
const script = (record) =>
  `#!/bin/sh\nprintf '%s\\n' "$*" >> '${record}'\n` +
  `case "$*" in *-b.service) echo "refused by the contract case" >&2; exit 1 ;; esac\n`;

export function prepare(ctx) {
  const r = rokan.exec("sh", ["-c", 'set -C && cat > "$1" && chmod 755 "$1"', "sh", FAKE], {
    stdin: script(`${ctx.data_dir}/systemctl.log`),
  });
  if (r.code !== 0) rokan.fail(`cannot create ${FAKE}: ${r.stderr.trim()}`);
}

export function uninstall() {
  rokan.log("uninstall ran");
}

export const actions = {
  run(ctx) {
    rokan.log(rokan.read(`${ctx.data_dir}/systemctl.log`) ?? "no record");
    if (rokan.read(FAKE) !== script(`${ctx.data_dir}/systemctl.log`)) rokan.fail(`${FAKE} is not the stand-in`);
    rokan.exec("rm", [FAKE]);
  },
};
