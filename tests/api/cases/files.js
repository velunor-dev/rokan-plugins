// rokan.read and rokan.write. Relative paths resolve against the data directory.
const mode = (path) => rokan.exec("ls", ["-l", path]).stdout.slice(0, 10);

export const actions = {
  run() {
    rokan.log(String(rokan.read("missing.txt")));
    rokan.write("new.txt", "one\0two é");
    rokan.log(rokan.read("new.txt") === "one\0two é" ? "same text" : "different text");
    rokan.log(`new file ${mode("new.txt")}`);
    rokan.exec("chmod", ["600", "new.txt"]);
    rokan.write("new.txt", "replaced");
    rokan.log(`replaced keeps ${mode("new.txt")} ${rokan.read("new.txt")}`);
    rokan.write("new.txt", "again", { mode: "0640" });
    rokan.log(`mode option ${mode("new.txt")}`);
    rokan.log(`temporary files left: ${rokan.exec("sh", ["-c", "ls -A | grep -c rokan"]).stdout.trim()}`);
  },
  form(ctx, args) {
    if (args.name === "a") rokan.write("new.txt", "x", { mode: "rw" });
    if (args.name === "b") rokan.write("no-such-dir/x.txt", "x");
    if (args.name === "c") rokan.write("new.txt", "x", { colour: "red" });
    if (args.name === "e") rokan.write("new.txt", "x", { mode: "+644" });
    rokan.exec("mkdir", ["-p", "dir"]);
    rokan.write("dir", "x");
  },
};
