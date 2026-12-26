// package_manager, distro and distro_version are left out of the list: they depend on the host running the tool.
function show(name) {
  return (ctx, args) => {
    const keys = Object.entries(ctx)
      .filter(([key]) => !["package_manager", "distro", "distro_version"].includes(key))
      .map(([key, value]) => `${key}:${value === null ? "null" : typeof value}`)
      .sort();
    rokan.log(`${name} ${keys.join(" ")}`);
    rokan.log(`${ctx.id} ${ctx.version} ${ctx.old_version} ${args} ${"distro_version" in ctx}`);
  };
}

export const prepare = show("prepare");
export const install = show("install");
export const update = show("update");
export const uninstall = show("uninstall");
