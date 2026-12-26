// Type checks apply to declared columns, on every row returned, before the result is cut to 1000 rows. Keys that are
// not declared columns are dropped without being looked at, whatever they hold, in row 1 and in row 1001 alike.
export const queries = {
  items() {
    return Array.from({ length: 1001 }, (_, i) =>
      i === 0 || i === 1000 ? { id: `r${i}`, extra: { nested: [true, null] } } : { id: `r${i}` });
  },
};
