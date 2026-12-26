export const actions = {
  run() {
    rokan.log(rokan.exec("sh", ["-c", 'id -un; pwd; echo "$HOME"'], { user: "nobody" }).stdout);
    rokan.exec("id", [], { user: "no-such-user-here" });
  },
};
