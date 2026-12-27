//! The plugin manifest: authors write `plugin.toml`, packages carry the canonical `plugin.json`, and both parse into
//! the same types. Validation uses character classes and lengths only, never regular expressions, so the agent and the
//! apps can share this code without a regex engine. The rules are documented in `docs/manifest.md` in the plugin
//! repository. Reading `plugin.toml` and writing `plugin.json` need feature `toml`; hosts read only `plugin.json`.
//! A manifest with themes or commands is for this computer (`is_local`) and takes nothing meant for a host. What a
//! manifest says about files of its package is checked with them, by `package::check_contents`.
//! A `Repository` is the software's official package source for one package manager. `{version}` and `{release}` in it
//! stand for the chosen version and the host's release (`fill`), and no other braces pass; `packages` and `services`
//! take `{version}` only, because `install_packages` and `units` do not know the release. `key` is the package file
//! with the public keys that sign it, `take` the only packages a host may ever take from it, `services` the managed
//! services in place of the fixed ones, and `releases` the versions each release can install, newest first.
//! `install_packages` and `units` answer for the version chosen from the source, or for the system's own packages
//! without one. The version need not be in `releases`: hosts keep the one they installed after the plugin stops
//! offering it, so checking a new choice is the host's job.

use crate::package::check_path;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The largest integer a JavaScript number holds exactly (`Number.MAX_SAFE_INTEGER`).
pub const MAX_SAFE: i64 = (1 << 53) - 1;
pub const API: u32 = 1;
pub const MANAGERS: [&str; 3] = ["apt", "dnf", "pacman"];
const SOURCE_MANAGERS: [&str; 2] = ["apt", "dnf"];
const REQUIRES: [&str; 1] = ["docker"];
const PERMISSIONS: [&str; 5] = ["network", "docker", "system-files", "users", "scheduled"];

pub type Text = BTreeMap<String, String>;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub api: u32,
    pub id: String,
    pub version: String,
    pub name: Text,
    pub summary: Text,
    #[serde(default)]
    pub description: Text,
    pub author: String,
    pub agent: String,
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub packages: Packages,
    #[serde(default)]
    pub services: Vec<Source>,
    #[serde(default)]
    pub ports: Vec<Port>,
    #[serde(default)]
    pub logs: Vec<Source>,
    #[serde(default)]
    pub queries: Vec<Query>,
    #[serde(default)]
    pub actions: Vec<Action>,
    #[serde(default)]
    pub sources: Vec<Repository>,
    #[serde(default)]
    pub themes: Vec<String>,
    #[serde(default)]
    pub commands: Vec<Command>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Repository {
    pub manager: String,
    pub url: String,
    pub suite: Option<String>,
    pub component: Option<String>,
    pub key: String,
    #[serde(default)]
    pub signed_metadata: bool,
    pub packages: Vec<String>,
    pub take: Vec<String>,
    pub pin: Option<String>,
    pub services: Option<Vec<String>>,
    pub releases: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub name: Text,
    pub command: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Packages {
    pub apt: Option<Vec<String>>,
    pub dnf: Option<Vec<String>>,
    pub pacman: Option<Vec<String>>,
}

/// A service or log source: fixed unit names, fixed log files (logs only), or the first column of a table query.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub unit: Option<PerManager>,
    pub file: Option<PerManager>,
    pub from: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum PerManager {
    Same(String),
    Each(Each),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Each {
    pub apt: Option<String>,
    pub dnf: Option<String>,
    pub pacman: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Port {
    pub port: u16,
    pub protocol: Protocol,
    pub label: Text,
    /// `<status query>.<column>` whose value the page shows as the port in use.
    pub current: Option<String>,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    Tcp,
    Udp,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    pub id: String,
    pub label: Text,
    #[serde(default)]
    pub kind: QueryKind,
    pub columns: Vec<Column>,
}

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueryKind {
    #[default]
    Table,
    Status,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Column {
    pub id: String,
    pub label: Text,
    #[serde(default)]
    pub kind: ColumnKind,
    pub chars: Option<String>,
    pub max: Option<u32>,
    pub ui: Option<ColumnUi>,
}

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColumnKind {
    #[default]
    Text,
    Number,
    Bytes,
    Bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColumnUi {
    pub format: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub id: String,
    pub label: Text,
    pub on: Option<String>,
    #[serde(default)]
    pub row: bool,
    #[serde(default)]
    pub danger: bool,
    /// Shown in the confirmation the apps ask before running the action: what can be lost.
    pub confirm: Option<Text>,
    #[serde(default)]
    pub long: bool,
    #[serde(default)]
    pub fields: Vec<Field>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub id: String,
    pub label: Text,
    pub kind: FieldKind,
    pub chars: Option<String>,
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub options: Option<Vec<Choice>>,
    pub options_from: Option<String>,
    pub default: Option<Value>,
    #[serde(default)]
    pub optional: bool,
    pub ui: Option<FieldUi>,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldKind {
    Text,
    Secret,
    Number,
    Bool,
    Choice,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldUi {
    pub visible: Option<String>,
    pub enabled: Option<String>,
    pub check: Option<String>,
    pub default: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub value: String,
    pub label: Text,
}

impl PerManager {
    pub fn get(&self, manager: &str) -> Option<&str> {
        match self {
            PerManager::Same(value) => Some(value),
            PerManager::Each(each) => match manager {
                "apt" => each.apt.as_deref(),
                "dnf" => each.dnf.as_deref(),
                "pacman" => each.pacman.as_deref(),
                _ => None,
            },
        }
    }

    fn values(&self) -> Vec<&str> {
        MANAGERS
            .iter()
            .filter_map(|m| self.get(m))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
}

impl Packages {
    pub fn get(&self, manager: &str) -> Option<&Vec<String>> {
        match manager {
            "apt" => self.apt.as_ref(),
            "dnf" => self.dnf.as_ref(),
            "pacman" => self.pacman.as_ref(),
            _ => None,
        }
    }
}

impl Repository {
    pub fn fill(template: &str, version: &str, release: &str) -> String {
        template.replace("{version}", version).replace("{release}", release)
    }
}

impl Manifest {
    #[cfg(feature = "toml")]
    pub fn from_toml(text: &str) -> Result<Manifest, String> {
        toml::from_str(text).map_err(|e| e.to_string().trim_end().to_owned())
    }

    pub fn from_json(bytes: &[u8]) -> Result<Manifest, String> {
        serde_json::from_slice(bytes).map_err(|e| e.to_string())
    }

    /// The package managers this plugin supports: the keys of `[packages]`, or all of them when it has none.
    pub fn managers(&self) -> Vec<&'static str> {
        let listed: Vec<_> = MANAGERS
            .into_iter()
            .filter(|m| self.packages.get(m).is_some())
            .collect();
        if listed.is_empty() { MANAGERS.to_vec() } else { listed }
    }

    pub fn is_local(&self) -> bool {
        !self.themes.is_empty() || !self.commands.is_empty()
    }

    pub(crate) fn host_parts(&self) -> impl Iterator<Item = &'static str> {
        [
            ("requires", !self.requires.is_empty()),
            ("permissions", !self.permissions.is_empty()),
            ("packages", MANAGERS.iter().any(|m| self.packages.get(m).is_some())),
            ("services", !self.services.is_empty()),
            ("ports", !self.ports.is_empty()),
            ("logs", !self.logs.is_empty()),
            ("queries", !self.queries.is_empty()),
            ("actions", !self.actions.is_empty()),
            ("sources", !self.sources.is_empty()),
        ]
        .into_iter()
        .filter_map(|(part, present)| present.then_some(part))
    }

    pub fn repository(&self, manager: &str) -> Option<&Repository> {
        self.sources.iter().find(|s| s.manager == manager)
    }

    /// The versions of all official sources, newest first.
    pub fn source_versions(&self) -> Vec<&str> {
        let parts = |v: &str| {
            v.split('.')
                .map(|part| part.parse().unwrap_or(u64::MAX))
                .collect::<Vec<_>>()
        };
        let versions = self.sources.iter().flat_map(|s| s.releases.values().flatten());
        let mut versions: Vec<&str> = versions.map(String::as_str).collect();
        versions.sort_by(|a, b| parts(b).cmp(&parts(a)).then(a.cmp(b)));
        versions.dedup();
        versions
    }

    pub fn install_packages(&self, manager: &str, source_version: Option<&str>) -> Vec<String> {
        match self.repository(manager).zip(source_version) {
            Some((source, version)) => filled(&source.packages, version),
            None => self.packages.get(manager).cloned().unwrap_or_default(),
        }
    }

    pub fn units(&self, manager: &str, source_version: Option<&str>) -> Vec<String> {
        self.source_units(manager, source_version).unwrap_or_else(|| {
            self.services
                .iter()
                .filter_map(|s| s.unit.as_ref()?.get(manager))
                .map(Into::into)
                .collect()
        })
    }

    pub(crate) fn source_units(&self, manager: &str, source_version: Option<&str>) -> Option<Vec<String>> {
        let (source, version) = self.repository(manager).zip(source_version)?;
        Some(filled(source.services.as_ref()?, version))
    }

    pub fn query(&self, id: &str) -> Option<&Query> {
        self.queries.iter().find(|q| q.id == id)
    }

    pub fn action(&self, id: &str) -> Option<&Action> {
        self.actions.iter().find(|a| a.id == id)
    }

    /// Every `ui.js` function the manifest names, as (place, property, function name).
    pub fn ui_functions(&self) -> Vec<(String, &'static str, &str)> {
        let mut out = Vec::new();
        for (qi, q) in self.queries.iter().enumerate() {
            for (ci, c) in q.columns.iter().enumerate() {
                if let Some(name) = c.ui.as_ref().and_then(|ui| ui.format.as_deref()) {
                    out.push((format!("queries[{qi}].columns[{ci}]"), "format", name));
                }
            }
        }
        for (ai, a) in self.actions.iter().enumerate() {
            for (fi, f) in a.fields.iter().enumerate() {
                let Some(ui) = &f.ui else { continue };
                let place = format!("actions[{ai}].fields[{fi}]");
                for (property, name) in [
                    ("visible", &ui.visible),
                    ("enabled", &ui.enabled),
                    ("check", &ui.check),
                    ("default", &ui.default),
                ] {
                    if let Some(name) = name {
                        out.push((place.clone(), property, name.as_str()));
                    }
                }
            }
        }
        out
    }

    pub fn validate(&self) -> Vec<String> {
        let mut e = Errors(Vec::new());
        if self.api != API {
            e.add("api", format!("must be {API}"));
        }
        if !plugin_id(&self.id) {
            e.add("id", "must be 2 to 32 characters: a-z first, then a-z, 0-9 or -");
        }
        if !version(&self.version) {
            e.add("version", "must be three dot-separated numbers such as 1.0.0");
        }
        if !version(&self.agent) {
            e.add("agent", "must be three dot-separated numbers such as 0.1.0");
        } else if ["0.0.", "0.1.0"].iter().any(|old| self.agent.starts_with(old)) {
            let new = [
                ("description", !self.description.is_empty()),
                ("sources", !self.sources.is_empty()),
                ("themes", !self.themes.is_empty()),
                ("commands", !self.commands.is_empty()),
            ];
            for (field, _) in new.iter().filter(|(_, used)| *used) {
                e.add(
                    "agent",
                    format!("must be at least 0.1.1, because older versions do not know {field}"),
                );
            }
        }
        e.text("name", &self.name, 64);
        e.text("summary", &self.summary, 200);
        if !self.description.is_empty() {
            e.lines("description", &self.description, 2000);
        }
        if !line(&self.author, 64) {
            e.add("author", "must be 1 to 64 characters without control characters");
        }
        e.words("requires", &self.requires, &REQUIRES);
        e.words("permissions", &self.permissions, &PERMISSIONS);

        for manager in MANAGERS {
            let Some(names) = self.packages.get(manager) else {
                continue;
            };
            if names.len() > 32 {
                e.add(format!("packages.{manager}"), "at most 32 packages");
            }
            for name in names.iter().filter(|n| !package(n)) {
                e.add(format!("packages.{manager}"), format!("{name:?} is not a package name"));
            }
        }
        e.unique("sources", self.sources.iter().map(|s| s.manager.as_str()));
        for (i, source) in self.sources.iter().enumerate() {
            e.source(&format!("sources[{i}]"), source, &self.packages);
        }
        if self.is_local() {
            for part in self.host_parts() {
                e.add(
                    part,
                    "a plugin with themes or commands runs on this computer and takes nothing for hosts",
                );
            }
        }
        if self.themes.len() > 32 {
            e.add("themes", "at most 32");
        }
        e.unique("themes", self.themes.iter().map(String::as_str));
        for theme in &self.themes {
            if !theme.ends_with(".json") || theme.contains('/') || check_path(theme).is_err() {
                e.add(
                    "themes",
                    format!("{theme:?} must be the name of a .json file at the top of the package"),
                );
            }
        }
        if self.commands.len() > 64 {
            e.add("commands", "at most 64");
        }
        for (i, c) in self.commands.iter().enumerate() {
            e.text(&format!("commands[{i}].name"), &c.name, 64);
            if !line(&c.command, 1000) {
                e.add(
                    format!("commands[{i}].command"),
                    "must be 1 to 1000 characters without control characters",
                );
            }
        }
        let managers = self.managers();
        for (list, sources, files) in [("services", &self.services, false), ("logs", &self.logs, true)] {
            if sources.len() > 8 {
                e.add(list, "at most 8");
            }
            for (i, source) in sources.iter().enumerate() {
                let path = format!("{list}[{i}]");
                let (names, valid, what): (_, fn(&str) -> bool, _) = match (&source.unit, &source.file, &source.from) {
                    (Some(names), None, None) => (names, unit, "a systemd service name (name.service)"),
                    (None, Some(names), None) if files => (names, log_file, "an absolute file path"),
                    (None, None, Some(from)) => {
                        e.table(&format!("{path}.from"), from, self);
                        if files && self.services.iter().any(|s| s.from.as_deref() == Some(from)) {
                            e.add(
                                format!("{path}.from"),
                                format!(
                                    "{from:?} already names [[services]]; one query names services or logs, not both"
                                ),
                            );
                        }
                        continue;
                    }
                    _ if files => {
                        e.add(&path, "needs exactly one of unit, file or from");
                        continue;
                    }
                    _ => {
                        e.add(&path, "needs unit or from");
                        continue;
                    }
                };
                let path = format!("{path}.{}", if source.unit.is_some() { "unit" } else { "file" });
                for value in names.values().into_iter().filter(|v| !valid(v)) {
                    e.add(&path, format!("{value:?} is not {what}"));
                }
                for manager in managers.iter().filter(|m| names.get(m).is_none()) {
                    e.add(&path, format!("needs a value for {manager}, which the plugin supports"));
                }
            }
        }

        if self.ports.len() > 16 {
            e.add("ports", "at most 16");
        }
        let mut seen_ports = BTreeSet::new();
        for (i, p) in self.ports.iter().enumerate() {
            if p.port == 0 {
                e.add(format!("ports[{i}].port"), "must be 1 to 65535");
            }
            if !seen_ports.insert((p.port, p.protocol)) {
                e.add(format!("ports[{i}]"), "is declared twice");
            }
            e.text(&format!("ports[{i}].label"), &p.label, 64);
            if let Some(current) = &p.current {
                let found = current.split_once('.').and_then(|(q, c)| {
                    self.query(q)
                        .filter(|q| q.kind == QueryKind::Status)
                        .and_then(|q| q.columns.iter().find(|col| col.id == c))
                });
                match found {
                    None => e.add(format!("ports[{i}].current"), "must be <status query>.<column>"),
                    Some(c) if c.kind != ColumnKind::Number => {
                        e.add(format!("ports[{i}].current"), "must name a number column")
                    }
                    Some(_) => {}
                }
            }
        }

        if self.queries.len() > 16 {
            e.add("queries", "at most 16");
        }
        e.unique("queries", self.queries.iter().map(|q| q.id.as_str()));
        for (qi, q) in self.queries.iter().enumerate() {
            let path = format!("queries[{qi}]");
            e.id(&format!("{path}.id"), &q.id);
            e.text(&format!("{path}.label"), &q.label, 64);
            let (most, msg) = match q.kind {
                QueryKind::Table => (8, "a table must have 1 to 8 columns"),
                QueryKind::Status => (16, "must have 1 to 16 columns"),
            };
            if q.columns.is_empty() || q.columns.len() > most {
                e.add(format!("{path}.columns"), msg);
            }
            e.unique(&format!("{path}.columns"), q.columns.iter().map(|c| c.id.as_str()));
            for (ci, c) in q.columns.iter().enumerate() {
                let path = format!("{path}.columns[{ci}]");
                e.id(&format!("{path}.id"), &c.id);
                e.text(&format!("{path}.label"), &c.label, 64);
                if ci == 0 && q.kind == QueryKind::Table {
                    match (&c.chars, c.max) {
                        (Some(spec), Some(max)) => {
                            if let Err(msg) = chars(spec) {
                                e.add(format!("{path}.chars"), msg);
                            }
                            if max == 0 || max > 1024 {
                                e.add(format!("{path}.max"), "must be 1 to 1024");
                            }
                            if c.kind != ColumnKind::Text {
                                e.add(
                                    format!("{path}.kind"),
                                    "the first column of a table identifies the row and must be text",
                                );
                            }
                        }
                        _ => e.add(
                            &path,
                            "the first column of a table identifies the row and needs chars and max",
                        ),
                    }
                } else if c.chars.is_some() || c.max.is_some() {
                    e.add(&path, "only the first column of a table takes chars and max");
                }
                if let Some(name) = c.ui.as_ref().and_then(|ui| ui.format.as_deref()) {
                    e.ui_name(&format!("{path}.ui.format"), name);
                }
            }
        }

        if self.actions.len() > 32 {
            e.add("actions", "at most 32");
        }
        e.unique("actions", self.actions.iter().map(|a| a.id.as_str()));
        for (ai, a) in self.actions.iter().enumerate() {
            let path = format!("actions[{ai}]");
            e.id(&format!("{path}.id"), &a.id);
            e.text(&format!("{path}.label"), &a.label, 64);
            if let Some(confirm) = &a.confirm {
                e.text(&format!("{path}.confirm"), confirm, 200);
                if !a.danger {
                    e.add(
                        format!("{path}.confirm"),
                        "only a danger = true action asks for confirmation",
                    );
                }
            }
            let target = a.on.as_deref().map(|on| (on, self.query(on)));
            let named = |on: &str| {
                self.services
                    .iter()
                    .chain(&self.logs)
                    .any(|s| s.from.as_deref() == Some(on))
            };
            match target {
                Some((on, None)) => e.add(format!("{path}.on"), format!("no query is called {on:?}")),
                Some((on, Some(_))) if named(on) => e.add(
                    format!("{path}.on"),
                    format!("{on:?} is shown through [[services]] or [[logs]], which have no buttons of their own"),
                ),
                Some((_, Some(q))) if a.row && q.kind != QueryKind::Table => {
                    e.add(format!("{path}.row"), "row actions belong to a table query")
                }
                None if a.row => e.add(format!("{path}.row"), "row actions need on = \"<table query>\""),
                _ => {}
            }
            if a.fields.len() > 16 {
                e.add(format!("{path}.fields"), "at most 16");
            }
            e.unique(&format!("{path}.fields"), a.fields.iter().map(|f| f.id.as_str()));
            for (fi, f) in a.fields.iter().enumerate() {
                e.field(&format!("{path}.fields[{fi}]"), f);
                if let Some(from) = &f.options_from {
                    e.table(&format!("{path}.fields[{fi}].options_from"), from, self);
                }
            }
        }
        e.0
    }
}

struct Errors(Vec<String>);

impl Errors {
    fn add(&mut self, path: impl AsRef<str>, msg: impl AsRef<str>) {
        self.0.push(format!("{}: {}", path.as_ref(), msg.as_ref()));
    }

    fn id(&mut self, path: &str, id: &str) {
        if !ident(id) {
            self.add(
                path,
                format!("{id:?} must be 1 to 32 characters: a-z first, then a-z, 0-9 or _"),
            );
        }
    }

    fn table(&mut self, path: &str, id: &str, m: &Manifest) {
        match m.query(id) {
            None => self.add(path, format!("no query is called {id:?}")),
            Some(q) if q.kind != QueryKind::Table => self.add(path, "must name a table query"),
            Some(_) => {}
        }
    }

    fn ui_name(&mut self, path: &str, name: &str) {
        let mut bytes = name.bytes();
        let ok = name.len() <= 64
            && bytes.next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
            && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !ok {
            self.add(path, format!("{name:?} is not a JavaScript function name"));
        }
    }

    fn source(&mut self, path: &str, s: &Repository, packages: &Packages) {
        let apt = s.manager == "apt";
        if !SOURCE_MANAGERS.contains(&s.manager.as_str()) {
            self.add(
                format!("{path}.manager"),
                format!("{:?} is not one of {SOURCE_MANAGERS:?}", s.manager),
            );
        } else if packages.get(&s.manager).is_none() {
            self.add(format!("{path}.manager"), format!("[packages] has no {}", s.manager));
        }
        if s.url
            .strip_prefix("https://")
            .is_none_or(|rest| rest.is_empty() || rest.starts_with('/'))
        {
            self.add(format!("{path}.url"), "must start with https:// and a host name");
        }
        let url = if apt {
            s.url.clone()
        } else {
            s.url.replace("$basearch", "")
        };
        if s.url.len() > 200 || !template(&url, 200, "A-Za-z0-9._~/:-") {
            self.add(
                format!("{path}.url"),
                "must be at most 200 characters of A-Za-z0-9._~/:-, {version}, {release} and, for dnf, $basearch",
            );
        }
        for (key, value) in [("suite", &s.suite), ("component", &s.component)] {
            match value {
                Some(value) if apt => self.template(&format!("{path}.{key}"), value, "a-z0-9./-"),
                Some(_) => self.add(format!("{path}.{key}"), "only for apt"),
                None if apt => self.add(format!("{path}.{key}"), "apt needs it"),
                None => {}
            }
        }
        match &s.pin {
            Some(pin) if apt => self.template(&format!("{path}.pin"), pin, PATTERN),
            Some(_) => self.add(format!("{path}.pin"), "only for apt"),
            None => {}
        }
        if apt && s.signed_metadata {
            self.add(format!("{path}.signed_metadata"), "only for dnf");
        }
        if let Err(msg) = check_path(&s.key) {
            self.add(format!("{path}.key"), msg);
        }
        for (key, list) in [("packages", &s.packages), ("take", &s.take)] {
            if !(1..=32).contains(&list.len()) {
                self.add(format!("{path}.{key}"), "must have 1 to 32 entries");
            }
        }
        for name in s.packages.iter().filter(|n| !package(&n.replace("{version}", "0"))) {
            self.add(format!("{path}.packages"), format!("{name:?} is not a package name"));
        }
        for pattern in &s.take {
            self.template(&format!("{path}.take"), pattern, PATTERN);
        }
        let services = s.services.as_deref().unwrap_or_default();
        if services.len() > 8 {
            self.add(format!("{path}.services"), "at most 8");
        }
        for name in services.iter().filter(|n| !unit(&n.replace("{version}", "0"))) {
            self.add(
                format!("{path}.services"),
                format!("{name:?} is not a systemd service name (name.service)"),
            );
        }
        if s.releases.is_empty() {
            self.add(format!("{path}.releases"), "must have at least one entry");
        }
        for (release, versions) in &s.releases {
            if !(1..=32).contains(&release.len())
                || !release.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            {
                self.add(
                    format!("{path}.releases"),
                    format!("{release:?} must be 1 to 32 characters of a-z and 0-9"),
                );
            }
            let path = format!("{path}.releases.{release}");
            if versions.is_empty() {
                self.add(&path, "must have at least one entry");
            }
            self.unique(&path, versions.iter().map(String::as_str));
            for version in versions.iter().filter(|v| !source_version(v)) {
                self.add(
                    &path,
                    format!("{version:?} must be dot-separated numbers of at most 16 characters"),
                );
            }
        }
    }

    fn template(&mut self, path: &str, value: &str, set: &str) {
        if !template(value, 128, set) {
            self.add(
                path,
                format!("{value:?} must be 1 to 128 characters of {set}, {{version}} and {{release}}"),
            );
        }
    }

    fn text(&mut self, path: &str, text: &Text, max: usize) {
        self.texts(path, text, max, line, "");
    }

    fn lines(&mut self, path: &str, text: &Text, max: usize) {
        let valid = |s: &str, max| line(&s.replace('\n', " "), max);
        self.texts(path, text, max, valid, " other than newlines");
    }

    fn texts(&mut self, path: &str, text: &Text, max: usize, valid: fn(&str, usize) -> bool, except: &str) {
        if !text.contains_key("en") {
            self.add(path, "needs an en entry");
        }
        for (lang, value) in text {
            if !lang_tag(lang) {
                self.add(path, format!("{lang:?} is not a language tag"));
            }
            if !valid(value, max) {
                self.add(
                    format!("{path}.{lang}"),
                    format!("must be 1 to {max} characters without control characters{except}"),
                );
            }
        }
    }

    fn words(&mut self, path: &str, words: &[String], allowed: &[&str]) {
        for w in words.iter().filter(|w| !allowed.contains(&w.as_str())) {
            self.add(path, format!("{w:?} is not one of {allowed:?}"));
        }
        self.unique(path, words.iter().map(String::as_str));
    }

    fn unique<'a>(&mut self, path: &str, ids: impl Iterator<Item = &'a str>) {
        let mut seen = BTreeSet::new();
        for id in ids {
            if !seen.insert(id) {
                self.add(path, format!("{id:?} appears twice"));
            }
        }
    }

    fn field(&mut self, path: &str, f: &Field) {
        self.id(&format!("{path}.id"), &f.id);
        if f.id == "row" {
            self.add(format!("{path}.id"), "\"row\" is reserved for the row identifier");
        }
        self.text(&format!("{path}.label"), &f.label, 64);
        let has = |set: bool, what: &str, errs: &mut Errors| {
            if set {
                errs.add(path, format!("a {:?} field does not take {what}", f.kind));
            }
        };
        if f.kind != FieldKind::Choice {
            has(f.options_from.is_some(), "options_from", self);
        }
        match f.kind {
            FieldKind::Text => {
                match &f.chars {
                    Some(spec) => {
                        if let Err(msg) = chars(spec) {
                            self.add(format!("{path}.chars"), msg);
                        }
                    }
                    None => self.add(path, "a text field needs chars"),
                }
                self.lengths(path, f, 4096);
                has(f.options.is_some(), "options", self);
            }
            FieldKind::Secret => {
                self.lengths(path, f, 1024);
                has(f.chars.is_some(), "chars", self);
                has(f.options.is_some(), "options", self);
                has(f.default.is_some(), "a default", self);
            }
            FieldKind::Number => {
                match (f.min, f.max) {
                    (Some(min), Some(max)) if ![min, max].iter().all(|n| (-MAX_SAFE..=MAX_SAFE).contains(n)) => self
                        .add(
                            path,
                            format!("min and max must be within ±{MAX_SAFE}, the integers JavaScript holds exactly"),
                        ),
                    (Some(min), Some(max)) if min > max => self.add(path, "min is greater than max"),
                    (Some(_), Some(_)) => {}
                    _ => self.add(path, "a number field needs min and max"),
                }
                has(f.chars.is_some(), "chars", self);
                has(f.options.is_some(), "options", self);
                has(f.optional, "optional", self);
            }
            FieldKind::Bool => {
                has(
                    f.chars.is_some() || f.min.is_some() || f.max.is_some(),
                    "chars, min or max",
                    self,
                );
                has(f.options.is_some(), "options", self);
                has(f.optional, "optional", self);
            }
            FieldKind::Choice => {
                match (&f.options, &f.options_from) {
                    (Some(_), Some(_)) => self.add(path, "takes options or options_from, not both"),
                    (None, Some(_)) => match &f.chars {
                        Some(spec) if f.max.is_some() => {
                            if let Err(msg) = chars(spec) {
                                self.add(format!("{path}.chars"), msg);
                            }
                            self.lengths(path, f, 4096);
                        }
                        _ => self.add(path, "a choice field with options_from needs chars and max"),
                    },
                    (Some(options), None) if !options.is_empty() && options.len() <= 64 => {
                        self.unique(&format!("{path}.options"), options.iter().map(|o| o.value.as_str()));
                        for (oi, o) in options.iter().enumerate() {
                            if !choice_value(&o.value) {
                                self.add(
                                    format!("{path}.options[{oi}].value"),
                                    "must be 1 to 64 characters of a-z, 0-9, _, . or -",
                                );
                            }
                            self.text(&format!("{path}.options[{oi}].label"), &o.label, 64);
                        }
                        has(
                            f.chars.is_some() || f.min.is_some() || f.max.is_some(),
                            "chars, min or max",
                            self,
                        );
                    }
                    _ => self.add(path, "a choice field needs 1 to 64 options, or options_from"),
                }
                has(f.optional, "optional", self);
            }
        }
        if let Some(Err(msg)) = f.default.as_ref().map(|d| check_value(f, d)) {
            self.add(format!("{path}.default"), msg);
        }
        if let Some(ui) = &f.ui {
            for (property, name) in [
                ("visible", &ui.visible),
                ("enabled", &ui.enabled),
                ("check", &ui.check),
                ("default", &ui.default),
            ] {
                if let Some(name) = name {
                    self.ui_name(&format!("{path}.ui.{property}"), name);
                }
            }
            if (ui.visible.is_some() || ui.enabled.is_some()) && check_value(f, &fixed_default(f)).is_err() {
                self.add(
                    path,
                    "ui.js can hide or disable this field, so its fixed default must be a valid value \
                     (give a valid default, or make it optional)",
                );
            }
        }
    }

    fn lengths(&mut self, path: &str, f: &Field, limit: i64) {
        match (f.min.unwrap_or(0), f.max) {
            (_, None) => self.add(path, format!("needs max (at most {limit})")),
            (min, Some(max)) if min < 0 || min > max || max < 1 || max > limit => {
                self.add(path, format!("needs 0 <= min <= max, 1 <= max <= {limit}"))
            }
            _ => {}
        }
    }
}

/// The value a field starts with when no `ui.js` runs and no current value fills it.
pub fn fixed_default(f: &Field) -> Value {
    if let Some(v) = &f.default {
        return v.clone();
    }
    match f.kind {
        FieldKind::Text | FieldKind::Secret => Value::from(""),
        FieldKind::Number => Value::from(f.min.unwrap_or(0)),
        FieldKind::Bool => Value::from(false),
        FieldKind::Choice => f
            .options
            .as_ref()
            .and_then(|o| o.first())
            .map_or(Value::from(""), |o| Value::from(o.value.as_str())),
    }
}

/// The hard rule for one field value; the agent applies it to every value a client sends.
pub fn check_value(f: &Field, v: &Value) -> Result<(), String> {
    let length = |s: &str| {
        let n = s.chars().count() as i64;
        let (min, max) = (f.min.unwrap_or(0), f.max.unwrap_or(0));
        if (s.is_empty() && f.optional) || (min..=max).contains(&n) {
            Ok(())
        } else {
            Err(format!("must be {min} to {max} characters"))
        }
    };
    match (f.kind, v) {
        (FieldKind::Text, Value::String(s)) | (FieldKind::Choice, Value::String(s)) if f.options.is_none() => {
            let set = chars(f.chars.as_deref().unwrap_or_default())?;
            if !in_set(set, s) {
                return Err(format!("may only contain {:?}", f.chars.as_deref().unwrap_or_default()));
            }
            length(s)
        }
        (FieldKind::Secret, Value::String(s)) => {
            if s.chars().any(char::is_control) {
                return Err("must not contain control characters".into());
            }
            length(s)
        }
        (FieldKind::Number, Value::Number(n)) => match n.as_i64() {
            Some(n) if (f.min.unwrap_or(i64::MIN)..=f.max.unwrap_or(i64::MAX)).contains(&n) => Ok(()),
            Some(_) => Err(format!(
                "must be {} to {}",
                f.min.unwrap_or(i64::MIN),
                f.max.unwrap_or(i64::MAX)
            )),
            None => Err("must be a whole number".into()),
        },
        (FieldKind::Bool, Value::Bool(_)) => Ok(()),
        (FieldKind::Choice, Value::String(s)) => {
            if f.options.iter().flatten().any(|o| &o.value == s) {
                Ok(())
            } else {
                Err("is not one of the options".into())
            }
        }
        (kind, _) => Err(format!("must be a {}", value_type(kind))),
    }
}

fn value_type(kind: FieldKind) -> &'static str {
    match kind {
        FieldKind::Text | FieldKind::Secret | FieldKind::Choice => "string",
        FieldKind::Number => "number",
        FieldKind::Bool => "boolean",
    }
}

/// A row identifier coming back from a client, checked against the first column of its table.
pub fn check_row(q: &Query, row: &str) -> Result<(), String> {
    let c = &q.columns[0];
    let set = chars(c.chars.as_deref().unwrap_or_default())?;
    let max = c.max.unwrap_or(0) as usize;
    if row.is_empty() || row.chars().count() > max || !in_set(set, row) {
        return Err(format!("is not a valid {:?} value", c.id));
    }
    Ok(())
}

/// Parses a character set such as `a-z0-9_`: printable ASCII, where `x-y` is a range and a `-` at either end is
/// itself. The result is a bit mask indexed by byte.
pub fn chars(spec: &str) -> Result<u128, String> {
    let b = spec.as_bytes();
    if b.is_empty() || b.len() > 128 || !b.iter().all(|c| (0x20..0x7f).contains(c)) {
        return Err("must be 1 to 128 printable ASCII characters".into());
    }
    let mut set = 0u128;
    let mut i = 0;
    while i < b.len() {
        if i + 2 < b.len() && b[i + 1] == b'-' {
            if b[i] > b[i + 2] {
                return Err(format!("range {}-{} is backwards", b[i] as char, b[i + 2] as char));
            }
            for c in b[i]..=b[i + 2] {
                set |= 1 << c;
            }
            i += 3;
        } else {
            set |= 1 << b[i];
            i += 1;
        }
    }
    Ok(set)
}

pub fn in_set(set: u128, s: &str) -> bool {
    s.bytes().all(|b| b < 128 && set >> b & 1 == 1)
}

pub fn plugin_id(s: &str) -> bool {
    (2..=32).contains(&s.len())
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn ident(s: &str) -> bool {
    (1..=32).contains(&s.len())
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub fn version(s: &str) -> bool {
    let parts: Vec<_> = s.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|p| {
            (1..=9).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()) && (p.len() == 1 || !p.starts_with('0'))
        })
}

fn filled(templates: &[String], version: &str) -> Vec<String> {
    templates.iter().map(|t| Repository::fill(t, version, "")).collect()
}

const PATTERN: &str = "A-Za-z0-9.+_:*-";

fn template(s: &str, max: usize, set: &str) -> bool {
    (1..=max).contains(&s.len()) && chars(set).is_ok_and(|set| in_set(set, &Repository::fill(s, "0", "0")))
}

fn source_version(s: &str) -> bool {
    s.len() <= 16
        && s.split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

fn lang_tag(s: &str) -> bool {
    (2..=16).contains(&s.len())
        && s.as_bytes()[0].is_ascii_alphabetic()
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn line(s: &str, max: usize) -> bool {
    let n = s.chars().count();
    (1..=max).contains(&n) && !s.chars().any(char::is_control)
}

pub fn package(s: &str) -> bool {
    (1..=128).contains(&s.len())
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && !s.ends_with('-')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"+._-".contains(&b))
}

/// A systemd service name as the agent accepts it.
pub fn unit(s: &str) -> bool {
    s.len() <= 256
        && !s.starts_with('-')
        && s.strip_suffix(".service").is_some_and(|name| !name.is_empty())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b":_.@-".contains(&b))
}

/// An absolute path to a log file: `/` then segments of `A-Za-z0-9._@:+-`, no `.` or `..` segments, at most 256 bytes.
pub fn log_file(s: &str) -> bool {
    s.len() <= 256
        && s.strip_prefix('/').is_some_and(|rest| {
            rest.split('/').all(|seg| {
                !seg.is_empty()
                    && seg != "."
                    && seg != ".."
                    && seg.bytes().all(|b| b.is_ascii_alphanumeric() || b"._@:+-".contains(&b))
            })
        })
}

fn choice_value(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b))
}

/// `plugin.json`: the manifest as JSON with object keys sorted and no whitespace, so the same `plugin.toml` always
/// gives the same bytes.
#[cfg(feature = "toml")]
pub fn canonical_json(toml_text: &str) -> Result<Vec<u8>, String> {
    let value: Value = toml::from_str(toml_text).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    write_sorted(&value, &mut out);
    Ok(out)
}

#[cfg(feature = "toml")]
fn write_sorted(v: &Value, out: &mut Vec<u8>) {
    match v {
        Value::Object(map) => {
            let mut entries: Vec<_> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            out.push(b'{');
            for (i, (k, v)) in entries.into_iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                out.extend(Value::String(k.clone()).to_string().into_bytes());
                out.push(b':');
                write_sorted(v, out);
            }
            out.push(b'}');
        }
        Value::Array(items) => {
            out.push(b'[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                write_sorted(item, out);
            }
            out.push(b']');
        }
        other => out.extend(other.to_string().into_bytes()),
    }
}
