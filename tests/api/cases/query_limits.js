export const queries = {
  items() {
    return Array.from({ length: 1001 }, (_, i) => ({ id: `r${i + 1}`, note: i === 0 ? "é".repeat(600) : "" }));
  },
  facts() {
    return [{ n: "not a number" }];
  },
};
