// The runtime removes control characters other than the newline from log text before it is stored or printed.
export const actions = {
  run() {
    rokan.log("a\tb\u0007c\nd\re\u001b[31mf\u007f");
  },
};
