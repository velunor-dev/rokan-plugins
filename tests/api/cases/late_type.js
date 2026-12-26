// Cell types are checked on every row returned, before the result is cut to 1000 rows: a wrong type in row 1001 is a
// script error even though that row would be dropped.
export const queries = {
  items() {
    return Array.from({ length: 1001 }, (_, i) => ({ id: `r${i}`, size: i === 1000 ? "wrong" : i }));
  },
};
