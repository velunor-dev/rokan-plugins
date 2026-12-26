// rokan.read refuses content that is not valid UTF-8 instead of replacing it, so a script cannot write a file back
// with bytes it never saw. exec output stays lossy: it is parsed and shown, never written back.
export const actions = {
  run() {
    rokan.exec("sh", ["-c", "printf 'ok \\303\\251\\n' > good.txt; printf 'a \\377 b\\n' > bad.txt"]);
    rokan.log(rokan.read("good.txt"));
    try {
      rokan.read("bad.txt");
    } catch (e) {
      rokan.log(`${e.name}: ${e.message}`);
    }
    rokan.log(rokan.exec("cat", ["bad.txt"]).stdout);
  },
};
