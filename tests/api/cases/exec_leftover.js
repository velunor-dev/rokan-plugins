// A program that leaves a process behind holding its output: rokan.exec returns about a second after the program
// exits, and the leftover dies with the engine's process group when the function returns.
export const actions = {
  run() {
    rokan.log(rokan.exec("sh", ["-c", "echo started; sleep 30 & echo $! > leftover.pid"]).stdout);
  },
  remove() {
    const pid = rokan.read("leftover.pid").trim();
    rokan.log(rokan.exec("sh", ["-c", `kill -0 ${pid} 2>/dev/null && echo alive || echo gone`]).stdout);
  },
};
