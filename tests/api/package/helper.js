globalThis.helperLoads = (globalThis.helperLoads ?? 0) + 1;
export const name = "helper";
export const loads = () => globalThis.helperLoads;
