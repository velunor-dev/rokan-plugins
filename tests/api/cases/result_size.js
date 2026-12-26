// A query result is at most 2 MiB as JSON.stringify returns it. facts returns exactly 2 MiB ([{"a":"…"}] is 10 bytes
// around the string) and is cut as usual; items returns one byte more and is a script error.
const LIMIT = 2 * 1024 * 1024;

export const queries = {
  facts() {
    return [{ a: "x".repeat(LIMIT - 10) }];
  },
  items() {
    return [{ note: "x".repeat(LIMIT - 13 + 1) }];
  },
};
