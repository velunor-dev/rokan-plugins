export const actions = {
  run() {
    const parts = [];
    for (;;) parts.push("x".repeat(1 << 20) + parts.length);
  },
};
