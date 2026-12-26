// A function is an own property of the exported queries or actions object: what the object inherits (constructor
// from Object.prototype, a method of its prototype) is not exported.
export const queries = {};

export const actions = Object.create(
  {
    inherited() {
      rokan.log("inherited ran");
    },
  },
  {
    own: {
      enumerable: true,
      value() {
        rokan.log("own ran");
      },
    },
  },
);
