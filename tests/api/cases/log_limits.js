// A call passes on at most 1000 log entries; past that, one last entry says the rest was dropped, nothing more is
// passed on, and the call goes on to its result. An entry longer than 1024 bytes is cut like a query string: to its
// first 1024 bytes, moved back to the start of a UTF-8 character, followed by "…". However long, it never fails the
// call.
export const actions = {
  run() {
    for (let i = 0; i < 1001; i++) rokan.log(String(i));
    rokan.log("after the limit");
  },
  form(ctx, args) {
    rokan.log("a");
    rokan.log("b".repeat(3 << 20));
    rokan.log('"'.repeat(3 << 19));
    rokan.log(`c${"é".repeat(600)}`);
    rokan.log("d");
    if (args.name === "f") rokan.fail("still running");
  },
};
