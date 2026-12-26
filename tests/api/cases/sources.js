// The services and logs calls list what the host would show: fixed entries and query-supplied names in manifest
// order. Only fixed services are managed (enabled and started on install); names from a query are for display and the
// start and stop buttons. A unit name is checked exactly like a fixed one. A log file is available only when it is an
// absolute, normalised path that resolves, after symbolic links, to a regular file under /var/log/; the fixed file
// follows the same rule. prepare (as root, in a disposable environment) creates a directory named for this run,
// refusing one that already exists, and the files; uninstall removes exactly those and then the directory, which
// fails if anything else was put there.
const DIR = "/var/log/rokan-contract-@RUN@";
const FILES = ["fixed.log", "real.log", "inside-link.log", "outside-link.log"];

export function prepare(ctx) {
  for (const args of [[DIR], [`${DIR}/dir.log`]]) {
    const r = rokan.exec("mkdir", args);
    if (r.code !== 0) rokan.fail(`mkdir ${args[0]}: ${r.stderr.trim()}`);
  }
  rokan.write(`${DIR}/fixed.log`, "fixed\n");
  rokan.write(`${DIR}/real.log`, "real\n");
  rokan.write(`${ctx.data_dir}/outside.log`, "outside\n");
  rokan.exec("ln", ["-s", `${DIR}/real.log`, `${DIR}/inside-link.log`]);
  rokan.exec("ln", ["-s", `${ctx.data_dir}/outside.log`, `${DIR}/outside-link.log`]);
}

export function uninstall() {
  rokan.exec("rm", ["-f", ...FILES.map((f) => `${DIR}/${f}`)]);
  const r = rokan.exec("rmdir", [`${DIR}/dir.log`, DIR]);
  if (r.code !== 0) rokan.fail(`rmdir: ${r.stderr.trim()}`);
}

export const queries = {
  units() {
    return ["a.service", "x@17-main.service", "-x.service", "Bad"].map((name) => ({ name }));
  },
  sources() {
    return [
      "b.service",
      `${DIR}/real.log`,
      `${DIR}/inside-link.log`,
      `${DIR}/outside-link.log`,
      `${DIR}/dir.log`,
      `${DIR}/missing.log`,
      "/etc/hosts",
      `${DIR}/../rokan-contract-@RUN@/real.log`,
      "rel.log",
    ].map((name) => ({ name }));
  },
};
