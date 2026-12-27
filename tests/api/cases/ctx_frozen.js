export function install(ctx) {
  try {
    ctx.version = "2.0.0";
  } catch (e) {
    rokan.log(`${e.name}: ${e.message}`);
  }
  rokan.log(`${ctx.version} ${Object.isFrozen(ctx)}`);
  rokan.log(`source_version ${JSON.stringify(ctx.source_version)}`);
}
