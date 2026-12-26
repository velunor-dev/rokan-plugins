// A default export is not a lifecycle function or a group of queries.
export default {
  install() {
    rokan.log("default install ran");
  },
  queries: {
    items() {
      return [];
    },
  },
};
