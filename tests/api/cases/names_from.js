// Queries named by [[services]] from and [[logs]] from: each name is checked as a fixed one would be, and rows whose
// name fails are flagged like rows with an invalid identifier, so the host never uses them.
export const queries = {
  units() {
    return ["a.service", "Bad", "x@17-main.service", "/var/log/a.log"].map((name) => ({ name }));
  },
  sources() {
    return ["/var/log/postgresql/p-17.log", "a.service", "rel.log", "/var/../x"].map((name) => ({ name }));
  },
};
