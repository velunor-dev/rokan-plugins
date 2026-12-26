export const queries = {
  items() {
    return [
      { id: "a", size: 1024, on: true, note: "first", extra: "dropped" },
      { id: "b", size: 1.5, note: 42, on: null },
      { id: "Bad id", size: 1 },
      { size: 2 },
    ];
  },
  facts() {
    return [{ a: "anything goes: Bad id ✓", n: -3 }, { a: "second row" }];
  },
};
