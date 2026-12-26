const owners = () => rokan.exec("ls", ["-l", "owned.txt"]).stdout.split(/\s+/);

export const actions = {
  run() {
    rokan.write("owned.txt", "x", { owner: "nobody", group: "nogroup", mode: "0600" });
    rokan.log(owners().slice(2, 4).join(" "));
    rokan.write("owned.txt", "y");
    rokan.log(owners().slice(0, 4).join(" "));
  },
};
