// A script without update: the caller runs install for an update, with ctx.old_version set. Lifecycle functions
// that are not exported are skipped.
export function install(ctx) {
  rokan.log(`install old_version=${ctx.old_version}`);
}
