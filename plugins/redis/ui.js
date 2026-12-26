// @ts-check

/** @param {{ password_required: boolean }} form */
export function password_used(form) {
  return form.password_required;
}

/**
 * @param {{ max_memory?: string }} row
 * @param {string} lang
 */
export function memory_limit(row, lang) {
  if (row.max_memory === "0") return lang === "zh-Hans" ? "不限" : "No limit";
  return row.max_memory ?? "";
}
