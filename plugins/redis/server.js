// @ts-check
// Redis on Debian and Ubuntu and from the official source; Valkey, the drop-in fork that Fedora, RHEL 10 and Arch ship
// instead, elsewhere. The official apt packages lie where Debian's do.
// Settings are read from the running server (CONFIG GET, INFO) and changed there; Redis writes them to its own config
// file (CONFIG REWRITE, comments kept). Nothing restarts, and nothing is remembered between calls.
// Every exchange with the server is one redis-cli run whose commands are one MULTI ... EXEC transaction: they run on
// one connection or not at all, and EXEC's single reply holds every result. A save is a transaction with CONFIG
// REWRITE alone (if Redis cannot write its file, nothing changes), then one with CONFIG SET of the values that differ
// and CONFIG REWRITE. Every save ends with that rewrite, also when nothing differs, so a save whose rewrite failed is
// finished by the next one. The first rewrites of a file change its bytes (Redis adds options, its users and a blank
// line); later ones with nothing changed leave them as they are (Redis 7.0 and 8.0).
// Replies are read strictly, in redis-cli's --no-raw form (strings in Redis's quoted form, errors as "(error) ...",
// arrays as numbered lines; its "(0.53s)" timing lines are dropped). Anything but the exact expected shape is "could
// not be read" or "the result is unknown", never a guess. One quirk is handled: INFO's QUEUED comes without its
// newline, because redis-cli prints INFO replies raw.
// The server is looked for at the addresses in the main config file only (unix socket, loopback bind addresses, other
// bind addresses), plus for the access form the addresses it gives; included files are not read. Sign-in tries the
// file's password, none, then a password typed in the form, which is how an interrupted password change is finished.
// A candidate that does not answer, refuses, cannot be read or is another process is skipped with its reason; the
// server used must be the process systemd runs for the service (INFO process_id = MainPID), and its config_file is
// the one named in every message. The access form is refused unless that is the main file the plugin reads.
// The CLI reads its commands from stdin, so no password is ever on a command line; arguments are Redis double-quoted
// strings with \xHH escapes. Queries work on any version; the two actions need Redis 7.0 (several values in one
// CONFIG SET, port and bind changeable at runtime) and say so on an older server.
// Arch's package gives root the config file, and its unit keeps /etc read-only, so Valkey could not save there at all.
// `install` makes the arrangement Debian's and RHEL's packages come with: the service owns its config directory, which
// others cannot enter, because the file holds the password (its owner does not matter: a rewrite replaces it). A tmpfiles
// rule keeps it so when the package's own rule for that directory is applied again (every boot, every package
// transaction); `uninstall` takes both files back and applies the package's rule at once.
// Known limit: the identity check and the two saving transactions are separate connections, so a service restarted in
// between (or a process ID reused) could be written to unchecked; that window is a few milliseconds and accepted.

/** @typedef {import("../../docs/rokan").Context} Context */

/** @type {Record<string, { conf: string, cli: string, unit: string }>} */
const LAYOUT = {
  apt: { conf: "/etc/redis/redis.conf", cli: "redis-cli", unit: "redis-server.service" },
  dnf: { conf: "/etc/valkey/valkey.conf", cli: "valkey-cli", unit: "valkey.service" },
  "dnf source": { conf: "/etc/redis/redis.conf", cli: "redis-cli", unit: "redis.service" },
  pacman: { conf: "/etc/valkey/valkey.conf", cli: "valkey-cli", unit: "valkey.service" },
};

/** @type {[string, string][]} */
const ARCH = [
  ["/etc/tmpfiles.d/rokan-valkey.conf", "z /etc/valkey 0750 valkey valkey\n"],
  ["/etc/systemd/system/valkey.service.d/rokan.conf", "[Service]\nReadWritePaths=/etc/valkey\nUMask=0027\n"],
];

const ARCH_RULE = "/usr/lib/tmpfiles.d/valkey.conf";

const UNITS = new Map([
  ["", 1n], ["b", 1n], ["k", 1000n], ["kb", 1024n], ["m", 1000n ** 2n], ["mb", 1024n ** 2n],
  ["g", 1000n ** 3n], ["gb", 1024n ** 3n],
]);
const MAX_BYTES = 2n ** 64n - 1n;
const SPACE = new Set([" ", "\t", "\n", "\v", "\f", "\r"]);
const ESCAPES = new Map([["n", "\n"], ["r", "\r"], ["t", "\t"], ["b", "\b"], ["a", "\x07"]]);
const SETTINGS = ["bind", "port", "unixsocket", "maxmemory", "maxmemory-policy", "requirepass", "aclfile"];
const REWRITE = '"CONFIG" "REWRITE"';

/** @param {Context} ctx */
function layout(ctx) {
  const manager = ctx.package_manager ?? "";
  return LAYOUT[manager === "dnf" && ctx.source_version !== null ? "dnf source" : manager] ??
    rokan.fail("This host's package manager is not supported.");
}

/**
 * Splits a line into raw tokens exactly where Redis's sdssplitargs does; null where Redis refuses the line.
 * @param {string} line
 */
function tokens(line) {
  const hex = (/** @type {string | undefined} */ c) => c !== undefined && /^[0-9a-fA-F]$/.test(c);
  const out = [];
  let i = 0;
  for (;;) {
    while (i < line.length && SPACE.has(line[i])) i++;
    if (i >= line.length) return out;
    const start = i;
    let quote = "";
    for (;;) {
      const c = line[i];
      if (quote === "") {
        if (c === undefined || SPACE.has(c)) break;
        if (c === '"' || c === "'") quote = c;
      } else if (c === undefined) {
        return null;
      } else if (c === quote) {
        if (i + 1 < line.length && !SPACE.has(line[i + 1])) return null;
        i++;
        break;
      } else if (c === "\\" && quote === '"') {
        i += line[i + 1] === "x" && hex(line[i + 2]) && hex(line[i + 3]) ? 3 : 1;
      } else if (c === "\\" && line[i + 1] === "'") {
        i++;
      }
      i++;
    }
    out.push(line.slice(start, i));
  }
}

/**
 * The text a raw token stands for, or null when its bytes are not UTF-8.
 * @param {string} token
 */
function decode(token) {
  const chars = Array.from(token);
  let bytes = "";
  let quote = "";
  for (let i = 0; i < chars.length; i++) {
    const c = chars[i];
    const next = chars[i + 1] ?? "";
    if (quote === "" && (c === '"' || c === "'")) {
      quote = c;
    } else if (c === quote) {
      quote = "";
    } else if (quote === '"' && c === "\\" && next === "x" && /^[0-9a-fA-F]{2}$/.test(chars.slice(i + 2, i + 4).join(""))) {
      bytes += `%${chars[i + 2]}${chars[i + 3]}`;
      i += 3;
    } else if (quote === '"' && c === "\\" && next !== "") {
      bytes += encodeURIComponent(ESCAPES.get(next) ?? next);
      i++;
    } else if (quote === "'" && c === "\\" && next === "'") {
      bytes += "'";
      i++;
    } else {
      bytes += encodeURIComponent(c);
    }
  }
  try {
    return decodeURIComponent(bytes);
  } catch {
    return null;
  }
}

/** @param {string} body a Redis string body */
const text = (body) => decode(`"${body}"`) ?? body;

/**
 * A Redis double-quoted string's body for `text`: printable ASCII as is, everything else as \xHH of its UTF-8 bytes.
 * @param {string} text
 */
function repr(text) {
  return text.replace(/[^ !#-[\]-~]/gu, (c) => encodeURIComponent(c).replace(/%/g, "\\x").toLowerCase());
}


/**
 * A memory size the way Redis reads one, in bytes, or null when Redis would refuse it.
 * @param {string} value
 */
function bytes(value) {
  const m = /^(\d{1,20})([a-z]{0,2})$/.exec(value.toLowerCase());
  const unit = m ? UNITS.get(m[2]) : undefined;
  if (!m || unit === undefined) return null;
  const n = BigInt(m[1]) * unit;
  return n <= MAX_BYTES ? n : null;
}

/**
 * Bytes in the largest of gb, mb or kb that divides them exactly, else in bytes.
 * @param {bigint} n
 */
function readable(n) {
  for (const [unit, size] of [["gb", 1024n ** 3n], ["mb", 1024n ** 2n], ["kb", 1024n]]) {
    if (n !== 0n && n % /** @type {bigint} */ (size) === 0n) return `${n / /** @type {bigint} */ (size)}${unit}`;
  }
  return String(n);
}

/**
 * What the main config file says about reaching the server: socket, bind addresses, port, the requirepass token as
 * written (null without one), the log file, and whether it includes other files (which are not read).
 * @param {Context} ctx
 */
function config(ctx) {
  const path = layout(ctx).conf;
  /** @type {string | null} */
  let content = null;
  try {
    content = rokan.read(path);
  } catch (e) {
    const message = e instanceof Error ? e.message : String(e);
    rokan.fail(message.includes("not valid UTF-8")
      ? `${path} is not valid UTF-8, so the address and password to connect with cannot be read from it. ` +
        "Change the settings by hand."
      : `${message}. The address and password to connect with cannot be read; change the settings by hand.`);
  }
  if (content === null) rokan.fail(`${path} does not exist. Reinstall the plugin to restore it.`);
  /** @type {Map<string, string[]>} */
  const found = new Map();
  for (const [n, line] of content.split("\n").entries()) {
    const trimmed = line.replace(/^[ \t\r\n]+|[ \t\r\n]+$/g, "");
    if (trimmed === "" || trimmed.startsWith("#")) continue;
    const words = tokens(trimmed);
    const name = words?.[0] === undefined ? null : decode(words[0])?.toLowerCase();
    if (!words || !name) {
      rokan.fail(`Line ${n + 1} of ${path} cannot be parsed the way Redis does. Change the settings by hand.`);
    }
    found.set(name, words.slice(1));
  }
  const value = (/** @type {string} */ name, /** @type {string} */ fallback) => {
    const raw = found.get(name)?.[0];
    const decoded = raw === undefined ? fallback : decode(raw);
    return decoded ?? rokan.fail(`The ${name} value in ${path} is not UTF-8. Change the settings by hand.`);
  };
  const password = found.get("requirepass")?.[0];
  return {
    socket: value("unixsocket", ""),
    binds: (found.get("bind") ?? ['"*"', '"-::*"']).map((b) => decode(b) ?? ""),
    port: value("port", "6379"),
    auth: password === undefined || decode(password) === "" ? null : password,
    logfile: value("logfile", ""),
    includes: found.has("include"),
  };
}

/**
 * The eight 16-bit groups of an IPv6 address, or null when it is not one.
 * @param {string} text
 */
function ipv6(text) {
  const halves = text.split("::");
  const part = (/** @type {string} */ s) => (s === "" ? [] : s.split(":"));
  const head = part(halves[0]);
  const tail = part(halves[1] ?? "");
  if (halves.length > 2 || (halves.length === 2 ? head.length + tail.length > 7 : head.length !== 8)) return null;
  const groups = halves.length === 2 ? [...head, ...Array(8 - head.length - tail.length).fill("0"), ...tail] : head;
  return groups.every((g) => /^[0-9a-fA-F]{1,4}$/.test(g)) ? groups.map((g) => Number.parseInt(g, 16)) : null;
}

/**
 * Whether an address (without its optional "-") is a loopback address: 127.0.0.0/8, or ::1 however it is written.
 * @param {string} address
 */
function loopback(address) {
  const v4 = /^(0|[1-9]\d{0,2})\.(0|[1-9]\d{0,2})\.(0|[1-9]\d{0,2})\.(0|[1-9]\d{0,2})$/.exec(address);
  if (v4) return v4[1] === "127" && v4.slice(2).every((n) => Number(n) <= 255);
  const v6 = ipv6(address);
  return v6 !== null && v6.every((g, i) => g === (i === 7 ? 1 : 0));
}

/**
 * Where to try the server, in order: the socket, then loopback addresses, then the other bind addresses.
 * @param {{ socket: string, binds: string[], port: string }} at
 */
function addresses(at) {
  const hosts = at.binds.map((b) => b.replace(/^-/, "")).filter(Boolean)
    .flatMap((h) => (h === "*" || h === "0.0.0.0" ? ["127.0.0.1"] : h === "::" || h === "::*" ? ["::1"] : [h]));
  const ordered = at.port === "0" ? [] : [...hosts.filter(loopback), ...hosts.filter((h) => !loopback(h))];
  return [
    ...(at.socket ? [{ args: ["-s", at.socket], where: at.socket }] : []),
    ...ordered.map((h) => ({ args: ["-h", h, "-p", at.port], where: h.includes(":") ? `[${h}]:${at.port}` : `${h}:${at.port}` })),
  ];
}

/**
 * @typedef {{ args: string[], where: string }} Address
 * @typedef {{ address: Address, auth: string | null }} Session
 * @typedef {{ value?: string, error?: string, array?: string[] }} Reply
 */

/** @param {string} s a reply word: a quoted string's body, or the word itself */
const body = (s) => (s.length >= 2 && s.startsWith('"') && s.endsWith('"') ? s.slice(1, -1) : s);

/**
 * Runs `commands` as one MULTI ... EXEC after AUTH, and reads the replies strictly: `down` (nothing answered), `auth`
 * (sign-in refused), `refused` (a command was refused before EXEC, so none ran), `unknown` (anything else), or the
 * EXEC results.
 * @param {Context} ctx
 * @param {Session} session
 * @param {string[]} commands
 * @returns {{ down: string } | { auth: string } | { refused: string } | { unknown: string } | { items: Reply[] }}
 */
function transaction(ctx, session, commands) {
  const program = layout(ctx).cli;
  const input = [...(session.auth === null ? [] : [`AUTH ${session.auth}`]), "MULTI", ...commands, "EXEC"].join("\n");
  let r;
  try {
    r = rokan.exec(program, ["--no-raw", ...session.address.args], { stdin: `${input}\n`, timeout: 20 });
  } catch (e) {
    return { unknown: e instanceof Error ? e.message : String(e) };
  }
  let out = r.stdout.replace(/\r/g, "").replace(/^\(\d+(?:\.\d+)?s\)\n/gm, "");
  if (out === "") return { down: r.stderr.split("\n").find(Boolean) ?? `${program} exited with ${r.code}` };
  const unknown = () => ({ unknown: out === "" ? "the reply ended early" : `unexpected reply ${JSON.stringify(out.split("\n")[0])}` });
  const take = (/** @type {RegExp} */ re) => {
    const m = re.exec(out);
    if (m) out = out.slice(m[0].length);
    return m;
  };
  const error = () => take(/^\(error\) (.*)\n/)?.[1];
  for (const step of [...(session.auth === null ? [] : ["AUTH"]), "MULTI"]) {
    if (take(/^OK\n/)) continue;
    const e = error();
    if (e !== undefined && (step === "AUTH" || /^NOAUTH/.test(e))) return { auth: e };
    return e === undefined ? unknown() : { unknown: e };
  }
  let refused;
  for (const _ of commands) {
    if (take(/^QUEUED\n?/)) continue;
    const e = error();
    if (e === undefined) return unknown();
    if (/^NOAUTH/.test(e)) return { auth: e };
    refused ??= e;
  }
  if (refused !== undefined) {
    return /^EXECABORT/.test(error() ?? "") && out === "" ? { refused } : unknown();
  }
  /** @type {Reply[]} */
  const items = [];
  for (let i = 1; i <= commands.length; i++) {
    const m = take(new RegExp(`^${i}\\) (.*)\\n`));
    if (!m) return unknown();
    const first = /^1\) (.*)$/.exec(m[1]);
    if (first) {
      const array = [body(first[1])];
      for (let n; (n = take(new RegExp(`^ {3}${array.length + 1}\\) (.*)\\n`)));) array.push(body(n[1]));
      items.push({ array });
    } else if (m[1] === "(empty array)") {
      items.push({ array: [] });
    } else if (m[1].startsWith("(error) ")) {
      items.push({ error: m[1].slice(8) });
    } else {
      items.push({ value: body(m[1]) });
    }
  }
  return out === "" ? { items } : unknown();
}

/**
 * Why a transaction gave no results.
 * @param {ReturnType<typeof transaction>} r
 */
const why = (r) => ("down" in r ? r.down : "auth" in r ? r.auth : "refused" in r ? r.refused : "unknown" in r ? r.unknown : "");

/**
 * Finds the service's own server and reads its settings, or fails saying why. Tries every address with the file's
 * password, then none, then `typed`; a candidate that fails is skipped with its reason. Accepts only the process
 * systemd runs for the unit.
 * @param {Context} ctx
 * @param {string} [typed] a password the user just entered
 * @param {Address[]} [extra] addresses the form asks for, tried after the file's
 */
function open(ctx, typed = "", extra = []) {
  const { unit, conf } = layout(ctx);
  let show;
  try {
    show = rokan.exec("systemctl", ["show", "-p", "ActiveState", "-p", "MainPID", unit]);
  } catch (e) {
    rokan.fail(`systemd could not be asked about ${unit} (${e instanceof Error ? e.message : String(e)}).`);
  }
  const state = /^ActiveState=(.+)$/m.exec(show.stdout)?.[1];
  const pid = /^MainPID=(\d+)$/m.exec(show.stdout)?.[1];
  if (show.code !== 0 || state === undefined || pid === undefined) {
    rokan.fail(`systemd could not be asked about ${unit} (${show.stderr.trim() || `systemctl exited with ${show.code}`}).`);
  }
  if (state !== "active") rokan.fail(`Redis is not running (${unit} is ${state}). Start it with the service's Start button.`);
  if (pid === "0") {
    rokan.fail(`${unit} is active but systemd names no main process for it, so its server cannot be told apart from ` +
      "any other; nothing was changed.");
  }
  const file = config(ctx);
  const auths = [...new Set([file.auth, null, typed ? `"${repr(typed)}"` : null])];
  const included = file.includes ? ` ${conf} includes other files, which may hold the settings that reach it.` : "";
  const seen = new Set();
  /** @type {Record<"down" | "unreadable" | "others", string[]>} */
  const skipped = { down: [], unreadable: [], others: [] };
  let refused = false;
  for (const address of [...addresses(file), ...extra]) {
    if (seen.has(address.where)) continue;
    seen.add(address.where);
    for (const auth of auths) {
      const r = transaction(ctx, { address, auth }, [...SETTINGS.map((name) => `"CONFIG" "GET" "${name}"`), '"INFO"']);
      if ("auth" in r) {
        refused = true;
        continue;
      }
      if ("down" in r) {
        skipped.down.push(`${address.where} (${r.down})`);
        break;
      }
      if (!("items" in r)) {
        skipped.unreadable.push(`${address.where} (${why(r)})`);
        break;
      }
      const values = new Map();
      for (const [i, name] of SETTINGS.entries()) {
        const array = r.items[i].array;
        if (array && (array.length === 0 || (array.length === 2 && array[0] === name))) values.set(name, array[1] ?? "");
      }
      const infoText = r.items[SETTINGS.length].value;
      const info = new Map(text(infoText ?? "").split(/\r?\n/).flatMap((line) => {
        const at = line.indexOf(":");
        return at > 0 && !line.startsWith("#") ? [[line.slice(0, at), line.slice(at + 1)]] : [];
      }));
      if (values.size < SETTINGS.length || !info.has("process_id")) {
        const bad = r.items.find((item) => item.error !== undefined)?.error ?? "replies of the wrong shape";
        skipped.unreadable.push(`${address.where} (${bad})`);
        break;
      }
      if (info.get("process_id") !== pid) {
        skipped.others.push(`${address.where} (process ${info.get("process_id")})`);
        break;
      }
      return { session: { address, auth }, now: values, info, file, real: info.get("config_file") ?? "" };
    }
  }
  if (refused) {
    const tried = [file.auth === null ? "" : `the one in ${conf}`, "none", typed ? "the one typed" : ""];
    rokan.fail(`Redis refused every password tried (${tried.filter(Boolean).join(", ")}). If a password change was ` +
      "interrupted, it may not have been saved: type the current password in the access settings and save to finish " +
      `it.${included}`);
  }
  if (skipped.unreadable.length > 0) {
    rokan.fail(`The settings of the Redis answering at ${skipped.unreadable.join(", ")} could not be read; nothing ` +
      "was changed.");
  }
  if (skipped.others.length > 0) {
    rokan.fail(`The Redis answering at ${skipped.others.join(", ")} is not the one ${unit} runs (process ${pid}); no ` +
      `settings were taken from it and nothing was changed.${included}`);
  }
  rokan.fail(`Redis (${unit}, process ${pid}) does not answer at ${skipped.down.join(", ") || `any address in ${conf}`}. ` +
    "If a change of port or bind addresses was interrupted, save the access settings again with the new ones to " +
    "finish it.");
}

const UNKNOWN = "check the settings shown after reloading, and save again if they are not what you asked for";

/**
 * Applies `changes` and saves: a transaction with CONFIG REWRITE alone that must succeed first, then one with CONFIG
 * SET and CONFIG REWRITE; each result is reported for what it says.
 * @param {Context} ctx
 * @param {ReturnType<typeof open>} found
 * @param {[string, string][]} changes names and string bodies
 */
function save(ctx, found, changes) {
  const version = found.info.get("redis_version") ?? "";
  if (!(Number.parseInt(version, 10) >= 7)) {
    rokan.fail(`Changing settings here needs Redis 7.0 or later; this server runs ${version || "an unknown version"}.`);
  }
  if (found.real === "") rokan.fail("Redis runs without a config file, so no change could be saved; nothing was changed.");
  const check = transaction(ctx, found.session, [REWRITE]);
  const checked = "items" in check ? check.items[0] : "refused" in check ? { error: check.refused } : null;
  if (checked === null) {
    rokan.fail(`Redis gave no clear answer to the check that it can write ${found.real} ` +
      `(${why(check)}). No setting was changed; ` +
      "save again.");
  }
  if (checked.value !== "OK") {
    rokan.fail(`Redis cannot write ${found.real} (${checked.error}), so nothing was changed.` +
      (ctx.package_manager === "pacman"
        ? " If valkey.service has been running since before this plugin was installed, restart it." : ""));
  }
  const names = changes.map(([name]) => name).join(", ");
  const set = changes.length === 0 ? [] : [`"CONFIG" "SET" ${changes.map(([n, v]) => `"${n}" "${v}"`).join(" ")}`];
  const r = transaction(ctx, found.session, [...set, REWRITE]);
  if ("refused" in r) rokan.fail(`Redis refused the new settings: ${r.refused.replace(/\.+$/, "")}. Nothing was changed.`);
  if (!("items" in r)) {
    rokan.fail(`The result is unknown (${why(r)}): ${UNKNOWN}.`);
  }
  const [applied, saved] = set.length > 0 ? r.items : [null, r.items[0]];
  if (applied?.error !== undefined) {
    rokan.fail(`Redis refused the new settings: ${applied.error.replace(/\.+$/, "")}. Nothing was changed.`);
  }
  if (applied && applied.value !== "OK") rokan.fail(`The result is unknown (CONFIG SET answered oddly): ${UNKNOWN}.`);
  if (applied) rokan.log(`Redis now runs with the new ${names}.`);
  if (saved.value === "OK") {
    rokan.log(applied ? `Saved them to ${found.real}.` : `Nothing differs from the running server; saved its settings to ${found.real}.`);
    return;
  }
  rokan.fail(`Redis runs ${applied ? "the new settings" : "settings"} that ${found.real} may not have: writing them ` +
    `failed (${saved.error ?? "no clear answer"}). Save the same settings again to finish, or restart the service to ` +
    "go back to the settings in the file.");
}

/**
 * @param {string} program
 * @param {string[]} args
 */
function run(program, args) {
  const r = rokan.exec(program, args);
  if (r.code !== 0) rokan.fail(`${program} ${args.join(" ")} failed: ${(r.stderr || r.stdout).trim()}`);
}

/** @param {Context} ctx */
export function install(ctx) {
  if (ctx.package_manager !== "pacman") return;
  for (const [path, text] of ARCH) {
    run("mkdir", ["-p", path.slice(0, path.lastIndexOf("/"))]);
    rokan.write(path, text);
  }
  run("systemd-tmpfiles", ["--create", ARCH[0][0]]);
  run("systemctl", ["daemon-reload"]);
}

/** @param {Context} ctx */
export function uninstall(ctx) {
  if (ctx.package_manager !== "pacman") return;
  run("rm", ["-f", ...ARCH.map(([path]) => path)]);
  if (rokan.read(ARCH_RULE) !== null) run("systemd-tmpfiles", ["--create", ARCH_RULE]);
  run("systemctl", ["daemon-reload"]);
}

export const queries = {
  /** @param {Context} ctx */
  settings(ctx) {
    const { now } = open(ctx);
    const get = (/** @type {string} */ name) => now.get(name) ?? "";
    return [{
      bind: text(get("bind")),
      port: Number(get("port")),
      max_memory: readable(BigInt(get("maxmemory"))),
      max_memory_policy: text(get("maxmemory-policy")),
      password_required: get("requirepass") !== "",
    }];
  },

  /**
   * The addresses as configured: the unix socket, and each bind address with the port unless TCP is off (port 0).
   * Optional ("-") addresses are marked so; Redis may not have been able to bind them.
   * @param {Context} ctx
   */
  status(ctx) {
    const { now, info } = open(ctx);
    const port = text(now.get("port") ?? "");
    const tcp = port === "0" ? [] : text(now.get("bind") ?? "").split(" ").filter(Boolean)
      .map((a) => {
        const host = a.replace(/^-/, "");
        return `${host.includes(":") ? `[${host}]` : host}:${port}${a.startsWith("-") ? " (optional)" : ""}`;
      });
    const socket = text(now.get("unixsocket") ?? "");
    return [{
      version: info.get("valkey_version") ?? info.get("redis_version"),
      memory: Number(info.get("used_memory")),
      clients: Number(info.get("connected_clients")),
      address: [...(socket ? [socket] : []), ...tcp].join(", "),
    }];
  },

  /**
   * The log: the file the config names, or the journal of the service when it logs to stdout.
   * @param {Context} ctx
   */
  logs(ctx) {
    return [{ source: config(ctx).logfile || layout(ctx).unit }];
  },
};

export const actions = {
  /**
   * @param {Context} ctx
   * @param {{ max_memory: string, max_memory_policy: string }} args
   */
  memory(ctx, args) {
    const memory = bytes(args.max_memory);
    if (memory === null) {
      rokan.fail(`Not a memory size: ${args.max_memory}. Use a number of bytes or a unit such as 512kb, 256mb or 2gb.`);
    }
    const found = open(ctx);
    /** @type {[string, string][]} */
    const changes = [["maxmemory", String(memory)], ["maxmemory-policy", args.max_memory_policy]];
    save(ctx, found, changes.filter(([name, value]) => found.now.get(name) !== value));
  },

  /**
   * @param {Context} ctx
   * @param {{ bind: string, port: number, password_required: boolean, password: string }} args
   */
  access(ctx, args) {
    if (!args.password_required && args.password) {
      rokan.fail("A new password was entered but \"Require a password\" is off. Turn it on, or clear the password.");
    }
    const bind = args.bind.split(/\s+/).filter(Boolean);
    if (bind.length === 0) rokan.fail("Enter at least one bind address, such as 127.0.0.1.");
    for (const word of bind) {
      if (!/^-?[0-9a-fA-F.:*]+$/.test(word)) rokan.fail(`Not a bind address: ${word}`);
    }
    const found = open(ctx, args.password, addresses({ socket: "", binds: bind, port: String(args.port) }));
    if (found.real !== layout(ctx).conf) {
      rokan.fail(`Redis runs with ${found.real || "no config file"}, not ${layout(ctx).conf}, where this page looks ` +
        "for its address and password, so after an access change the page could not find it again. Change access " +
        "settings by hand.");
    }
    if (found.now.get("port") === "0") {
      rokan.fail("Redis has TCP turned off (port 0) and is reached through its unix socket only; change its access " +
        "settings by hand.");
    }
    if (!found.file.socket && !bind.some((b) => loopback(b) || ["*", "0.0.0.0", "::", "::*"].includes(b))) {
      rokan.fail("Keep 127.0.0.1 among the bind addresses, without a leading \"-\", so that this page can still reach " +
        "the server.");
    }
    const current = found.now.get("requirepass") ?? "";
    if (args.password_required && !args.password && current === "") rokan.fail("Enter a password to require one.");
    /** @type {[string, string][]} */
    const changes = [["bind", repr(bind.join(" "))], ["port", String(args.port)]];
    if (!args.password_required) changes.push(["requirepass", ""]);
    const differ = changes.filter(([name, value]) => found.now.get(name) !== value);
    if (args.password_required && args.password) differ.push(["requirepass", repr(args.password)]);
    const aclfile = text(found.now.get("aclfile") ?? "");
    if (aclfile && differ.some(([name]) => name === "requirepass")) {
      rokan.fail(`Redis takes its users and passwords from ${aclfile} (aclfile), where requirepass does not last; ` +
        "change the password there by hand.");
    }
    save(ctx, found, differ);
  },
};
