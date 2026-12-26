// The 1024-byte limit counts the part of a string that is kept, cut back to a UTF-8 boundary; "…" is added after it.
export const queries = {
  items() {
    return [
      { id: "a", note: `${"a".repeat(1023)}é` },
      { id: "b", note: "a".repeat(1024) },
      { id: "c", note: `${"a".repeat(1022)}é` },
    ];
  },
};
