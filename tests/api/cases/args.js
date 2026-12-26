export const actions = {
  form(ctx, args) {
    rokan.log(JSON.stringify(args, Object.keys(args).sort()));
  },
  remove(ctx, args) {
    rokan.log(args.row);
  },
};
