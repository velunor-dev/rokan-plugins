// The full shape of the services and logs calls: a from query that fails becomes one entry { from, error } and the
// call still succeeds; a row without a name is an unavailable entry whose name is null.
export const queries = {
  units() {
    rokan.fail("no units here");
  },
  sources() {
    return [{ name: null }, {}, { name: "c.service" }];
  },
};
