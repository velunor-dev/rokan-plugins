// Identifiers are compared over everything the query returned, before the result is cut to 1000 rows: the first row
// shares its identifier with row 1001, which is dropped, and is still flagged.
export const queries = {
  items() {
    return Array.from({ length: 1001 }, (_, i) => ({ id: i === 0 || i === 1000 ? "dup" : `r${i}` }));
  },
};
