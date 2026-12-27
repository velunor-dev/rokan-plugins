# Rokan plugins

Plugins for [Rokan](https://rokan.dev): packages that install and manage server
software through the Rokan agent, or add themes and quick commands to Rokan itself.

| Directory | Contents |
|---|---|
| `plugins/` | The plugin sources. For servers: [Redis](plugins/redis) and [PostgreSQL](plugins/postgresql). For Rokan itself: [Catppuccin](plugins/catppuccin) themes and [Docker commands](plugins/docker-commands). |
| `docs/` | How plugins work: [manifest](docs/manifest.md), [`server.js`](docs/server-js.md), [`ui.js`](docs/ui-js.md), [types](docs/rokan.d.ts), [packages](docs/package.md), [testing](docs/testing.md). |
| `skill/rokan-plugin/` | A [skill](skill/rokan-plugin/SKILL.md) for AI agents that write plugins. Claude Code and Codex find it when they work in this repository; elsewhere, copy the directory into the agent's skills. |
| `schema/` | The manifest's JSON Schema, for editors. |
| `core/` | `rokan-plugin-core`: the manifest, the package archive, the call rules and the script engine, shared by the tool and the agent. |
| `tools/` | `rokan-plugin`: `check`, `pack`, `run` and `manifest` a plugin, and `index` a directory of packages. |
| `tests/api/` | The `server.js` contract as data, run by `rokan-plugin-core` for the tool and the agent. |
| `tests/e2e/` | Scenario scripts that run each server plugin against the real software in a systemd container. |

The plugin format is not stable yet. Rokan 0.1.0 is the first version that uses it; plugins whose manifest says
`agent = "0.1.1"` need a later one.

Licensed under the MIT License.
