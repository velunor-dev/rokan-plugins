// Identifiers are checked as returned, before any cut: a row whose identifier is invalid or shared is shown but
// gets no row actions, and an identifier that is cut for length can never become a valid one.
export const queries = {
  items() {
    return [{ id: "aaaaaaaa" }, { id: "aaaaaaaaa" }, { id: "dup" }, { id: "ok" }, { id: "dup" }, { id: "x".repeat(1100) }];
  },
};
