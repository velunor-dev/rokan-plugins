export const actions = {
  run() {
    rokan.exec("no-such-program-anywhere");
  },
  form() {
    rokan.exec("sleep", ["5"], { timeout: 0.3 });
  },
  remove() {
    rokan.exec("true", [], { stdin_text: "typo" });
  },
};
