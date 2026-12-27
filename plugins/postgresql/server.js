// @ts-check
// PostgreSQL, managed through psql as the postgres system user over the local socket (peer authentication).
// The SQL is fixed text. Names travel as psql variables and psql quotes them (:"name"), so no SQL is built from
// input. Passwords travel on psql's stdin, read by \password: with no terminal (rokan.exec never gives one) it reads
// them as plain lines, then sends the server only the password encrypted as the server's password_encryption says
// (a SCRAM-SHA-256 verifier by default since PostgreSQL 14, an MD5 hash under md5). A password never appears on a
// command line, in a process listing, in SQL text or in the server log.
// A cluster this plugin initialises gets Debian's access rules: system accounts over the socket, passwords over TCP.
// The defaults would refuse every password on RHEL (ident) and let every local account in as any role on Arch (trust).

/** @typedef {import("../../docs/rokan").Context} Context */

const PASSWORDS = "--auth-host=scram-sha-256";
const SETUP = ["env", `PGSETUP_INITDB_OPTIONS=${PASSWORDS}`];

/**
 * @typedef {{ psql: string, unit: string, cluster?: { data: string, init: string[], user?: string } }} Layout
 * `cluster` is the one to initialise, absent where the package creates its own.
 */

/** @type {Record<string, Layout>} */
const LAYOUT = {
  apt: { psql: "psql", unit: "postgresql.service" },
  dnf: {
    psql: "psql",
    unit: "postgresql.service",
    cluster: { data: "/var/lib/pgsql/data", init: [...SETUP, "postgresql-setup", "--initdb"] },
  },
  pacman: {
    psql: "psql",
    unit: "postgresql.service",
    cluster: {
      data: "/var/lib/postgres/data",
      init: ["initdb", "--auth-local=peer", PASSWORDS, "--locale=C.UTF-8", "--encoding=UTF8", "-D", "/var/lib/postgres/data"],
      user: "postgres",
    },
  },
};

/**
 * The official dnf packages keep each major version in directories and a unit of its own; the official apt packages are
 * laid out as Debian's.
 * @param {Context} ctx
 * @returns {Layout}
 */
function layout(ctx) {
  const v = ctx.source_version;
  if (ctx.package_manager !== "dnf" || v === null) return LAYOUT[ctx.package_manager ?? "apt"];
  const bin = `/usr/pgsql-${v}/bin`;
  return {
    psql: `${bin}/psql`,
    unit: `postgresql-${v}.service`,
    cluster: { data: `/var/lib/pgsql/${v}/data`, init: [...SETUP, `${bin}/postgresql-${v}-setup`, "initdb"] },
  };
}

/**
 * What names the server of the chosen version: a host can run other major versions beside it, and psql alone goes to
 * whichever listens on the default port. The port is the fourth line of postmaster.pid.
 * @param {Context} ctx
 */
function server(ctx) {
  const v = ctx.source_version;
  if (v === null) return [];
  if (ctx.package_manager === "apt") return ["--cluster", `${v}/main`];
  const running = rokan.read(`/var/lib/pgsql/${v}/data/postmaster.pid`);
  return running === null ? rokan.fail(`postgresql-${v}.service is not running.`) : ["-p", running.split("\n")[3]];
}

/**
 * psql's error lines without the "psql:<stdin>:3: ERROR:  " prefixes and the password prompts.
 * @param {string} stderr
 */
function reason(stderr) {
  const lines = stderr
    .split("\n")
    .filter((line) => line && !line.startsWith("Enter "))
    .map((line) => line.replace(/^psql:[^:]*:\d+: /, "").replace(/^[A-Z]+:\s+/, ""));
  return lines.length > 0 ? lines.join("; ") : "psql failed";
}

/**
 * @param {Context} ctx
 * @param {string} input
 * @param {Record<string, string>} [vars]
 */
function psql(ctx, input, vars = {}) {
  const args = [...server(ctx), "-X", "-q", "-A", "-t", "-v", "ON_ERROR_STOP=1", "-d", "postgres"];
  for (const [name, value] of Object.entries(vars)) args.push("-v", `${name}=${value}`);
  args.push("-f", "-");
  const r = rokan.exec(layout(ctx).psql, args, { user: "postgres", stdin: input });
  if (r.code !== 0) rokan.fail(reason(r.stderr));
  return r.stdout;
}

/** @param {string} password */
const setPassword = (password) => `\\password :"name"\n${password}\n${password}\n`;

/**
 * Debian creates and starts a cluster when the package installs; Fedora, RHEL and Arch need one initialised first,
 * unless one is already there. When that cannot be told, nothing is initialised.
 * @param {Context} ctx
 */
export function install(ctx) {
  const { cluster } = layout(ctx);
  if (!cluster) return;
  const { data, init: [program, ...args], user } = cluster;
  let version = null;
  try {
    version = rokan.read(`${data}/PG_VERSION`);
  } catch (e) {
    rokan.fail(`Cannot tell whether a database cluster already exists in ${data} ` +
      `(${e instanceof Error ? e.message : e}), so none is initialised. Check that directory by hand.`);
  }
  if (version !== null) return;
  const r = rokan.exec(program, args, user ? { user } : {});
  for (const line of (r.stdout + r.stderr).split("\n")) if (line) rokan.log(line);
  if (r.code !== 0) rokan.fail("Initialising the database cluster failed.");
}

/**
 * Debian's clusters as `pg_lsclusters` lists them: version, name, port, status and owner, none of which can contain
 * a space, then the data directory and the log file, which can. The log is null when what follows the first five
 * columns is not exactly two words, rather than a guess. Empty elsewhere, where the single cluster runs as the
 * managed service and logs to the journal.
 * @param {Context} ctx
 */
function clusters(ctx) {
  if (ctx.package_manager !== "apt") return [];
  const r = rokan.exec("pg_lsclusters", ["--no-header"]);
  if (r.code !== 0) rokan.fail(`pg_lsclusters failed: ${r.stderr.split("\n")[0]}`);
  return r.stdout.split("\n").filter(Boolean).map((line) => {
    const fields = line.trim().split(/\s+/);
    return { version: fields[0], name: fields[1], log: fields.length === 7 ? fields[6] : null };
  });
}

export const queries = {
  /**
   * The clusters' own units, for display and their buttons (postgresql.service itself is in the manifest).
   * @param {Context} ctx
   */
  units(ctx) {
    return clusters(ctx).map((c) => ({ unit: `postgresql@${c.version}-${c.name}.service` }));
  },

  /** @param {Context} ctx */
  logs(ctx) {
    const found = clusters(ctx).map((c) => ({ source: c.log }));
    return found.length > 0 ? found : [{ source: layout(ctx).unit }];
  },

  /** @param {Context} ctx */
  databases(ctx) {
    return JSON.parse(psql(ctx, `
SELECT coalesce(json_agg(json_build_object('name', d.datname, 'owner', r.rolname, 'size', pg_database_size(d.oid))
                         ORDER BY d.datname), '[]')
FROM pg_database d JOIN pg_roles r ON r.oid = d.datdba
WHERE NOT d.datistemplate;
`));
  },

  /** @param {Context} ctx */
  roles(ctx) {
    return JSON.parse(psql(ctx, String.raw`
SELECT coalesce(json_agg(json_build_object('name', rolname, 'login', rolcanlogin, 'superuser', rolsuper)
                         ORDER BY rolname), '[]')
FROM pg_roles
WHERE rolname NOT LIKE 'pg\_%';
`));
  },
};

export const actions = {
  /** @param {Context} ctx @param {{ name: string, owner: string }} args */
  create_database(ctx, args) {
    psql(ctx, 'CREATE DATABASE :"name" OWNER :"owner";\n', { name: args.name, owner: args.owner });
  },

  /** @param {Context} ctx @param {{ row: string }} args */
  drop_database(ctx, args) {
    if (args.row === "postgres") {
      rokan.fail("The postgres database is used for maintenance and cannot be deleted here.");
    }
    psql(ctx, 'DROP DATABASE :"name" WITH (FORCE);\n', { name: args.row });
  },

  /** @param {Context} ctx @param {{ name: string, password: string }} args */
  create_role(ctx, args) {
    psql(ctx, `BEGIN;\nCREATE ROLE :"name" LOGIN;\n${setPassword(args.password)}COMMIT;\n`, { name: args.name });
  },

  /** @param {Context} ctx @param {{ row: string, password: string }} args */
  set_password(ctx, args) {
    psql(ctx, setPassword(args.password), { name: args.row });
  },

  /** @param {Context} ctx @param {{ row: string }} args */
  drop_role(ctx, args) {
    psql(ctx, 'DROP ROLE :"name";\n', { name: args.row });
  },
};
