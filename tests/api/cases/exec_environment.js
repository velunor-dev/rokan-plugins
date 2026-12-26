// The engine's environment, inherited by programs: only PATH, LC_ALL, HOME (the data directory) and
// DEBIAN_FRONTEND; the data directory (mode 0700) as working directory; umask 022; a new session without a terminal.
export const actions = {
  run(ctx) {
    const env = rokan.exec("env").stdout.trim().split("\n")
      .map((line) => (line === `HOME=${ctx.data_dir}` ? "HOME=<data_dir>" : line))
      .sort();
    rokan.log(env.join(" "));
    rokan.log(rokan.exec("pwd").stdout === `${ctx.data_dir}\n` ? "cwd=<data_dir>" : "cwd=other");
    rokan.log(`data_dir=${rokan.exec("ls", ["-ld", ctx.data_dir]).stdout.slice(0, 10)}`);
    rokan.log(`umask=${rokan.exec("sh", ["-c", "umask"]).stdout.trim()}`);
    rokan.log(`tty=${rokan.exec("sh", ["-c", "true 2>/dev/null </dev/tty && echo yes || echo no"]).stdout.trim()}`);
  },
};
