# `ui.js` conventions

`ui.js` is optional. It is an ES module of small pure functions the client runs to compute properties that change as the user
types: whether a field is shown or enabled, a hint under a field, a field's starting value, a cell's display text.
It never builds interface: the manifest decides what is on the page ([manifest.md](manifest.md)).

**Every page must work without `ui.js`.** A client without a JavaScript engine (a phone, or any client before
`ui.js` support lands) ignores every `ui` table and uses the fixed values: every field shown and enabled, no hints, defaults
from `default`, cells shown by their column kind. The agent checks every value against the manifest whatever the
client did, so `ui.js` can only improve the form, never be what makes it correct. `rokan-plugin check` checks the
page under both assumptions.

## Shape

```js
// @ts-check

export function password_used(form) {     // visible / enabled: return a boolean
  return form.password_required;
}

export function role_name(form, lang) {   // check: return a hint, or nothing when there is nothing to say
  if (form.name.startsWith("pg_")) {
    return lang === "zh-Hans" ? "以 pg_ 开头的名称由 PostgreSQL 保留" : "Names starting with pg_ are reserved";
  }
}

export function memory_limit(row, lang) { // format: return the cell's display text
  return row.max_memory === "0" ? "No limit" : row.max_memory;
}
```

Every export is a function named somewhere in the manifest (`check` reports unused and missing ones); keep helpers
unexported. Names follow the manifest's rule (letters, digits and `_`, not starting with a digit). `ui.js` is a single
file: it imports nothing, so a client needs only `ui.js` and `plugin.json`. Types for the function shapes are in
[`rokan.d.ts`](rokan.d.ts) (`Visible`, `Enabled`, `Check`, `Default`, `Format`).

## Function kinds

| Manifest key | Called with | Returns | When |
|---|---|---|---|
| field `ui.visible` | `(form, lang)` | boolean | whenever a value in the form changes |
| field `ui.enabled` | `(form, lang)` | boolean | same |
| field `ui.check` | `(form, lang)` | string, or `undefined`/`null` | same; the string is shown as a hint by the field and does not block submitting |
| field `ui.default` | `(form, lang)` | a value valid for the field | when the form opens, and when other values change while the field is untouched |
| column `ui.format` | `(row, lang)` | string | when the query's rows arrive |

- `form` maps each field id to its current value. A `secret` field appears as its length (a number), never its text.
- `row` maps column ids to the row's values, as the query returned them after the agent's checks.
- `lang` is the language the app is showing (`en`, `zh-Hans`, …). Text returned to the user is the plugin's own; give
  it per language and fall back to English.

If a function throws, returns the wrong type, or runs past its budget (16 MiB of engine memory and 1 s, for loading
the module and for each call), the client uses the fixed value instead and shows a note on the plugin page.

## Environment

The language's built-ins, without `eval` or the `Function` constructor, as in [server-js.md](server-js.md#environment).
There is nothing else: no `rokan` object, no imports, no files, network or credentials, no way to reach the agent.
`Date` and `Math.random` exist because they are part of the language, but functions should be quick and depend only
on their arguments.

`rokan-plugin check` loads `ui.js`, then calls every `visible`, `enabled`, `check` and `default` function once with
each form's fixed defaults (secrets as length 0) and the language `en`, and reports errors, wrong result types and time-outs (in `check` the 1 s covers loading and all calls together).
`format` functions are not called, because there is no data to call them with.
