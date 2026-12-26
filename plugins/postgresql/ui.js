// @ts-check

/**
 * @param {{ name: string }} form
 * @param {string} lang
 */
export function role_name(form, lang) {
  if (form.name.startsWith("pg_")) {
    return lang === "zh-Hans" ? "以 pg_ 开头的名称由 PostgreSQL 保留" : "Names starting with pg_ are reserved by PostgreSQL";
  }
}
