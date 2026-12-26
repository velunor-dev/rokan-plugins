import { name, loads } from "./helper.js";
import mod from "./sub/mod.js";

// Dynamic import() is settled while the module is evaluated, so its outcome can be awaited at the top level.
let dynamic;
try {
  dynamic = `loaded ${(await import("./helper.js")).name}`;
} catch (e) {
  dynamic = `${e.name}: ${e.message}`;
}

export const actions = {
  run() {
    rokan.log(`${name} ${loads()} ${mod}`);
    rokan.log(dynamic);
  },
};
