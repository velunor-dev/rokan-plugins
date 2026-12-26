export const actions = {
  run() {
    rokan.log("before");
    rokan.fail("Nothing to do: the thing is missing.");
  },
  remove() {
    try {
      rokan.fail("caught");
    } catch (e) {
      rokan.log(`caught fail: ${e.name} ${e.message}`);
    }
    try {
      rokan.exec("no-such-program-anywhere");
    } catch (e) {
      rokan.log(e.message);
    }
    throw new Error("boom");
  },
};

export const queries = {
  facts() {
    const t = undefined;
    return t.field;
  },
};

export function install() {
  throw "a plain string";
}
