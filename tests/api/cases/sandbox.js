// The language's built-ins and the rokan object, nothing else: no eval, no code from strings, no host modules.
const names = ["eval", "Function", "require", "process", "console", "print", "std", "os", "performance", "fetch",
  "setTimeout", "queueMicrotask", "Deno", "Bun", "JSON", "Date", "RegExp", "Map", "Promise", "Proxy", "rokan"];

function attempt(f) {
  try {
    return `ok ${f()}`;
  } catch (e) {
    return `${e.name}: ${e.message}`;
  }
}

export const actions = {
  run() {
    rokan.log(names.map((name) => `${name}=${typeof globalThis[name]}`).join(" "));
    rokan.log(attempt(() => new Function("return 1")()));
    rokan.log(attempt(() => (function () {}).constructor("return 1")()));
    rokan.log(attempt(() => (async function () {}).constructor("return 1")));
    rokan.log(attempt(() => (() => {}) instanceof Function));
    rokan.log(attempt(() => { rokan.exec = null; return typeof rokan.exec; }));
    rokan.log(attempt(() => JSON.parse('{"a":[1,2]}').a.length + /b+/.exec("abbc")[0].length));
  },
};
