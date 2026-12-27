// Types for plugin scripts, part of the contract in server-js.md and ui-js.md. Plain JavaScript files opt in with
// `// @ts-check` and a JSDoc import such as
//   /** @typedef {import("../../docs/rokan").Context} Context */
// which also brings the global `rokan` object into scope. Nothing is compiled: the agent and the apps run the .js
// files as they are.

/** A read-only description of the call; the first argument of every server.js function. */
export interface Context {
  /** Plugin id. */
  readonly id: string;
  /** Plugin version being run. */
  readonly version: string;
  /** Absolute path of this version's unpacked package. Changes with every version. */
  readonly package_dir: string;
  /** Absolute path of the plugin's data directory (mode 0700), kept across versions. Also the working directory. */
  readonly data_dir: string;
  /** null only under `rokan-plugin run` on a host with none of the three. */
  readonly package_manager: "apt" | "dnf" | "pacman" | null;
  /** `ID` from /etc/os-release, such as "debian", "ubuntu", "fedora", "rocky", "arch". */
  readonly distro: string | null;
  /** `VERSION_ID` from /etc/os-release, such as "12", "24.04", "9.5"; null on Arch. */
  readonly distro_version: string | null;
  readonly arch: "x86_64" | "aarch64";
  /** The version chosen from the plugin's official package source, such as "18"; null for the system's own packages. */
  readonly source_version: string | null;
  /** The version being replaced, during `update` only. */
  readonly old_version: string | null;
}

/** An action's field values by field id. Row actions also get `row`, the row's identifier. */
export type Args = Record<string, string | number | boolean>;

/** One query row: column id to cell. null or a missing key is an empty cell. */
export type Row = Record<string, string | number | boolean | null>;

export interface ExecOptions {
  /** Written to the program's standard input; without it stdin is /dev/null. Use it for secrets. */
  stdin?: string;
  /** Seconds (> 0). The program is killed when it runs longer, and rokan.exec throws. */
  timeout?: number;
  /** Run as this system user: its uid, primary gid and supplementary groups, HOME its home, working directory /. */
  user?: string;
}

export interface ExecResult {
  /** Exit code; 128 + signal number when a signal killed the program. A non-zero code is not an error. */
  code: number;
  /** Output decoded as UTF-8, invalid sequences replaced with U+FFFD. */
  stdout: string;
  stderr: string;
}

export interface WriteOptions {
  /** Octal, 3 or 4 digits, such as "0640". */
  mode?: string;
  /** User name. */
  owner?: string;
  /** Group name. */
  group?: string;
}

/** The host object, available to server.js only. Every function is synchronous. */
export interface Rokan {
  /** Runs a program directly, without a shell, and waits for it. Throws when it cannot start or times out. */
  exec(program: string, args?: string[], opts?: ExecOptions): ExecResult;
  /** The whole file as text, or null when it does not exist; throws when it is not valid UTF-8. Relative to the data directory. */
  read(path: string): string | null;
  /** Replaces the file atomically, writing `text` as UTF-8. An existing file keeps its mode, owner and group. */
  write(path: string, text: string, opts?: WriteOptions): void;
  /** One entry of output for the user: any value, converted with String; it may span several lines. */
  log(text: unknown): void;
  /** Ends the call with this message for the user. Throws an Error named "RokanFail"; never returns. */
  fail(message: string): never;
}

declare global {
  const rokan: Readonly<Rokan>;
}

/** The exports server.js may have; every one is optional. Functions must not be async. */
export interface ServerScript {
  prepare?(ctx: Context): void;
  install?(ctx: Context): void;
  update?(ctx: Context): void;
  uninstall?(ctx: Context): void;
  /** One function per [[queries]] id. */
  queries?: Record<string, (ctx: Context) => Row[]>;
  /** One function per [[actions]] id. */
  actions?: Record<string, (ctx: Context, args: Args) => void>;
}

/** A form's current values by field id; a secret field is its length, never its text. */
export type Form = Record<string, string | number | boolean>;

/** The shapes of ui.js exports, by the manifest key that names them. */
export type Visible = (form: Form, lang: string) => boolean;
export type Enabled = (form: Form, lang: string) => boolean;
export type Check = (form: Form, lang: string) => string | undefined | null;
export type Default = (form: Form, lang: string) => string | number | boolean;
export type Format = (row: Row, lang: string) => string;
