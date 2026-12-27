//! Manifest rules: one valid manifest, then one edit per rule with the error it must produce. The rules for official
//! sources and for plugins of this computer are held against the schema too, except `NOT_IN_SCHEMA`: references between
//! parts, `$basearch` with apt and control characters.

use rokan_plugin_core::manifest::{self, Manifest, Repository};
use rokan_plugin_core::package;
use serde_json::json;
use std::path::Path;
use std::process::Command;

const BASE: &str = r#"
api = 1
id = "demo"
version = "1.2.3"
name = { en = "Demo", zh-Hans = "演示" }
summary = { en = "A demo" }
author = "Rokan"
agent = "0.1.0"

[packages]
apt = ["demo-server"]
dnf = ["demo"]

[[services]]
unit = { apt = "demo-server.service", dnf = "demo.service" }

[[ports]]
port = 80
protocol = "tcp"
label = { en = "Web" }

[[logs]]
unit = "demo.service"

[[queries]]
id = "items"
label = { en = "Items" }
columns = [
  { id = "name", label = { en = "Name" }, chars = "a-z0-9_", max = 16 },
  { id = "size", label = { en = "Size" }, kind = "bytes", ui = { format = "size" } },
]

[[actions]]
id = "create"
on = "items"
label = { en = "New" }
fields = [
  { id = "name", kind = "text", chars = "a-z", min = 1, max = 16, label = { en = "Name" }, ui = { check = "check_name" } },
  { id = "secret", kind = "secret", min = 8, max = 64, optional = true, label = { en = "Secret" }, ui = { visible = "wants" } },
]

[[actions]]
id = "remove"
on = "items"
row = true
danger = true
label = { en = "Delete" }
"#;

fn errors(text: &str) -> Vec<String> {
    match Manifest::from_toml(text) {
        Ok(m) => m.validate(),
        Err(e) => vec![e],
    }
}

#[test]
fn a_table_holds_fewer_columns_than_a_status() {
    let with = |kind: &str, count: usize| {
        let extra: String = (2..count)
            .map(|i| format!("  {{ id = \"c{i}\", label = {{ en = \"C\" }} }},\n"))
            .collect();
        let toml = BASE.replacen(
            "kind = \"bytes\", ui = { format = \"size\" } },\n",
            &format!("kind = \"bytes\" }},\n{extra}"),
            1,
        );
        match kind {
            "status" => toml
                .replacen("id = \"items\"\n", "id = \"items\"\nkind = \"status\"\n", 1)
                .replacen(", chars = \"a-z0-9_\", max = 16 }", " }", 1)
                .replacen("row = true\n", "", 1),
            _ => toml,
        }
    };
    assert_eq!(errors(&with("table", 8)), Vec::<String>::new());
    assert_eq!(
        errors(&with("table", 9)),
        ["queries[0].columns: a table must have 1 to 8 columns"]
    );
    assert_eq!(errors(&with("status", 16)), Vec::<String>::new());
    assert_eq!(
        errors(&with("status", 17)),
        ["queries[0].columns: must have 1 to 16 columns"]
    );
}

#[test]
fn base_is_valid() {
    assert_eq!(errors(BASE), Vec::<String>::new());
    let m = Manifest::from_toml(BASE).unwrap();
    assert_eq!(m.managers(), ["apt", "dnf"]);
    let names: Vec<_> = m
        .ui_functions()
        .into_iter()
        .map(|(_, p, n)| format!("{p}={n}"))
        .collect();
    assert_eq!(names, ["format=size", "check=check_name", "visible=wants"]);
}

#[test]
fn every_rule_has_an_error() {
    let cases: &[(&str, &str, &str)] = &[
        ("api = 1", "api = 2", "api: must be 1"),
        ("id = \"demo\"", "id = \"Demo\"", "id: must be 2 to 32"),
        ("id = \"demo\"", "id = \"d\"", "id: must be 2 to 32"),
        ("version = \"1.2.3\"", "version = \"1.2\"", "version: must be three"),
        ("version = \"1.2.3\"", "version = \"1.02.3\"", "version: must be three"),
        ("agent = \"0.1.0\"", "agent = \"latest\"", "agent: must be three"),
        (
            "name = { en = \"Demo\", zh-Hans = \"演示\" }",
            "name = { zh-Hans = \"演示\" }",
            "name: needs an en entry",
        ),
        (
            "name = { en = \"Demo\", zh-Hans = \"演示\" }",
            "name = { en = \"A\\nB\" }",
            "name.en: must be 1 to 64",
        ),
        (
            "summary = { en = \"A demo\" }",
            "summary = { en = \"x\", \"z h\" = \"y\" }",
            "is not a language tag",
        ),
        ("author = \"Rokan\"", "author = \"\"", "author: must be 1 to 64"),
        (
            "agent = \"0.1.0\"",
            "agent = \"0.1.0\"\nrequires = [\"podman\"]",
            "requires: \"podman\" is not one of",
        ),
        (
            "agent = \"0.1.0\"",
            "agent = \"0.1.0\"\npermissions = [\"network\", \"network\"]",
            "\"network\" appears twice",
        ),
        (
            "agent = \"0.1.0\"",
            "agent = \"0.1.0\"\nlicence = \"x\"",
            "unknown field `licence`",
        ),
        (
            "dnf = [\"demo\"]",
            "dnf = [\"-demo\"]",
            "packages.dnf: \"-demo\" is not a package name",
        ),
        ("dnf = [\"demo\"]", "dnf = [\"demo; rm\"]", "is not a package name"),
        ("dnf = [\"demo\"]", "dnf = [\"demo-\"]", "is not a package name"),
        (
            "{ apt = \"demo-server.service\", dnf = \"demo.service\" }",
            "{ apt = \"demo-server.service\" }",
            "services[0].unit: needs a value for dnf",
        ),
        (
            "unit = \"demo.service\"",
            "unit = \"demo\"",
            "logs[0].unit: \"demo\" is not a systemd service name",
        ),
        (
            "unit = \"demo.service\"",
            "unit = \"demo@*.service\"",
            "is not a systemd service name",
        ),
        ("port = 80", "port = 0", "ports[0].port: must be 1 to 65535"),
        ("port = 80", "port = 70000", "invalid value"),
        ("protocol = \"tcp\"", "protocol = \"sctp\"", "unknown variant `sctp`"),
        ("id = \"items\"", "id = \"Items\"", "queries[0].id: \"Items\" must be"),
        (
            "chars = \"a-z0-9_\", max = 16 }",
            "}",
            "the first column of a table identifies the row and needs chars and max",
        ),
        (
            "chars = \"a-z0-9_\", max = 16",
            "chars = \"z-a\", max = 16",
            "range z-a is backwards",
        ),
        (
            "chars = \"a-z0-9_\", max = 16",
            "chars = \"a-z\", max = 2000",
            "queries[0].columns[0].max: must be 1 to 1024",
        ),
        (
            "kind = \"bytes\", ui",
            "kind = \"bytes\", max = 3, ui",
            "only the first column of a table takes chars and max",
        ),
        (
            "ui = { format = \"size\" }",
            "ui = { format = \"1size\" }",
            "is not a JavaScript function name",
        ),
        (
            "on = \"items\"\nlabel = { en = \"New\" }",
            "on = \"things\"\nlabel = { en = \"New\" }",
            "actions[0].on: no query is called \"things\"",
        ),
        (
            "on = \"items\"\nrow = true",
            "row = true",
            "actions[1].row: row actions need on",
        ),
        (
            "{ id = \"name\", kind = \"text\", chars = \"a-z\",",
            "{ id = \"name\", kind = \"text\",",
            "a text field needs chars",
        ),
        (
            "chars = \"a-z\", min = 1, max = 16",
            "chars = \"a-z\", min = 1",
            "needs max",
        ),
        (
            "chars = \"a-z\", min = 1, max = 16",
            "chars = \"a-z\", min = 20, max = 16",
            "needs 0 <= min <= max",
        ),
        (
            "chars = \"a-z\", min = 1, max = 16",
            "chars = \"a-zé\", min = 1, max = 16",
            "printable ASCII",
        ),
        (
            "chars = \"a-z\", min = 1, max = 16",
            "chars = \"a-z\", min = 1, max = 16, default = \"A\"",
            "actions[0].fields[0].default: may only contain",
        ),
        (
            "{ id = \"name\", kind = \"text\"",
            "{ id = \"row\", kind = \"text\"",
            "\"row\" is reserved",
        ),
        (
            "kind = \"secret\", min = 8, max = 64, optional = true",
            "kind = \"secret\", min = 8, max = 64",
            "ui.js can hide or disable this field",
        ),
        (
            "kind = \"secret\", min = 8, max = 64",
            "kind = \"secret\", min = 8, max = 64, default = \"x\"",
            "does not take a default",
        ),
        (
            "kind = \"secret\", min = 8, max = 64",
            "kind = \"secret\", chars = \"a\", min = 8, max = 64",
            "does not take chars",
        ),
        (
            "kind = \"secret\", min = 8, max = 64",
            "kind = \"secret\", min = 8, max = 5000",
            "1 <= max <= 1024",
        ),
        (
            "kind = \"secret\", min = 8, max = 64, optional = true",
            "kind = \"number\", min = 1, max = 9, optional = true",
            "does not take optional",
        ),
        (
            "kind = \"secret\", min = 8, max = 64, optional = true",
            "kind = \"number\", min = 1",
            "a number field needs min and max",
        ),
        (
            "kind = \"secret\", min = 8, max = 64, optional = true",
            "kind = \"number\", min = 1, max = 9007199254740992",
            "min and max must be within ±9007199254740991",
        ),
        (
            "kind = \"secret\", min = 8, max = 64, optional = true",
            "kind = \"number\", min = -9007199254740992, max = 1",
            "min and max must be within ±9007199254740991",
        ),
        (
            "kind = \"secret\", min = 8, max = 64, optional = true",
            "kind = \"number\", min = 1, max = 9, default = 10",
            "default: must be 1 to 9",
        ),
        (
            "kind = \"secret\", min = 8, max = 64, optional = true",
            "kind = \"bool\", default = 1",
            "default: must be a boolean",
        ),
        (
            "kind = \"secret\", min = 8, max = 64, optional = true",
            "kind = \"choice\"",
            "a choice field needs 1 to 64 options",
        ),
        (
            "kind = \"secret\", min = 8, max = 64, optional = true",
            "kind = \"choice\", options = [{ value = \"A\", label = { en = \"A\" } }]",
            "must be 1 to 64 characters of a-z",
        ),
        (
            "kind = \"secret\", min = 8, max = 64, optional = true",
            "kind = \"choice\", default = \"b\", options = [{ value = \"a\", label = { en = \"A\" } }]",
            "default: is not one of the options",
        ),
        (
            "kind = \"secret\", min = 8, max = 64, optional = true",
            "kind = \"password\"",
            "unknown variant `password`",
        ),
        (
            "id = \"remove\"",
            "id = \"create\"",
            "actions: \"create\" appears twice",
        ),
    ];
    for (from, to, expected) in cases {
        assert!(BASE.contains(from), "{from:?} is not in the base manifest");
        let text = BASE.replacen(from, to, 1);
        let got = errors(&text);
        assert!(
            got.iter().any(|e| e.contains(expected)),
            "{to:?}: expected {expected:?}, got {got:?}"
        );
    }
}

#[test]
fn packages_decide_the_managers() {
    let all = BASE.replace("[packages]\napt = [\"demo-server\"]\ndnf = [\"demo\"]\n", "");
    let m = Manifest::from_toml(&all).unwrap();
    assert_eq!(m.managers(), ["apt", "dnf", "pacman"]);
    assert!(m.validate().iter().any(|e| e.contains("needs a value for pacman")));
}

#[test]
fn values() {
    let m = Manifest::from_toml(BASE).unwrap();
    let name = &m.actions[0].fields[0];
    let secret = &m.actions[0].fields[1];
    for (field, value, ok) in [
        (name, json!("abc"), true),
        (name, json!(""), false),
        (name, json!("abc1"), false),
        (name, json!(3), false),
        (secret, json!(""), true),
        (secret, json!("1234567"), false),
        (secret, json!("пароль密码ok"), true),
        (secret, json!("tab\there"), false),
        (secret, json!("bidi\u{202e}xxxx"), true),
    ] {
        assert_eq!(manifest::check_value(field, &value).is_ok(), ok, "{} {value}", field.id);
    }
    let wide = BASE.replace(
        "kind = \"secret\", min = 8, max = 64, optional = true",
        "kind = \"number\", min = -9007199254740991, max = 9007199254740991",
    );
    let wide = Manifest::from_toml(&wide).unwrap();
    let number = &wide.actions[0].fields[1];
    for (value, ok) in [
        (json!(9007199254740991_i64), true),
        (json!(-9007199254740991_i64), true),
        (json!(9007199254740992_i64), false),
        (json!(1.5), false),
    ] {
        assert_eq!(manifest::check_value(number, &value).is_ok(), ok, "{value}");
    }
    let q = &m.queries[0];
    for (row, ok) in [
        ("abc_1", true),
        ("", false),
        ("a b", false),
        ("aaaaaaaaaaaaaaaaa", false),
    ] {
        assert_eq!(manifest::check_row(q, row).is_ok(), ok, "{row:?}");
    }
}

#[test]
fn chars_spec() {
    let set = manifest::chars("a-c-").unwrap();
    assert!(manifest::in_set(set, "abc-"));
    assert!(!manifest::in_set(set, "d"));
    let set = manifest::chars("-x").unwrap();
    assert!(manifest::in_set(set, "-x") && !manifest::in_set(set, "y"));
    assert!(manifest::chars("").is_err());
    assert!(manifest::chars("a\tb").is_err());
}

#[test]
fn canonical_json_is_sorted_and_parses_back() {
    let reordered =
        BASE.replacen("author = \"Rokan\"\n", "", 1)
            .replacen("api = 1\n", "api = 1\nauthor = \"Rokan\"\n", 1);
    let a = manifest::canonical_json(BASE).unwrap();
    assert_eq!(a, manifest::canonical_json(&reordered).unwrap());
    let m = Manifest::from_json(&a).unwrap();
    assert!(m.validate().is_empty());
}

#[test]
fn canonical_json_bytes() {
    let toml = r#"
version = "1.0.0"
id = "x"
api = 1
summary = { en = "A b", de = "C" }
name = { en = "X" }
author = "R"
agent = "0.1.0"

[[ports]]
port = 80
protocol = "tcp"
label = { en = "Web" }
"#;
    let expected = concat!(
        r#"{"agent":"0.1.0","api":1,"author":"R","id":"x","name":{"en":"X"},"#,
        r#""ports":[{"label":{"en":"Web"},"port":80,"protocol":"tcp"}],"#,
        r#""summary":{"de":"C","en":"A b"},"version":"1.0.0"}"#
    );
    assert_eq!(
        String::from_utf8(manifest::canonical_json(toml).unwrap()).unwrap(),
        expected
    );
}

const SOURCES: &str = r#"
api = 1
id = "demo"
version = "1.0.0"
name = { en = "Demo" }
summary = { en = "A demo" }
author = "Rokan"
agent = "0.1.0"

[[services]]
from = "units"

[[logs]]
from = "sources"

[[logs]]
file = { apt = "/var/log/demo/demo.log", dnf = "/var/log/demo.log", pacman = "/var/log/demo.log" }

[[ports]]
port = 6379
protocol = "tcp"
label = { en = "Clients" }
current = "settings.port"

[[queries]]
id = "units"
label = { en = "Units" }
columns = [{ id = "unit", label = { en = "Unit" }, chars = "A-Za-z0-9:_.@-", max = 256 }]

[[queries]]
id = "sources"
label = { en = "Logs" }
columns = [{ id = "source", label = { en = "Source" }, chars = "A-Za-z0-9:_.@/+-", max = 256 }]

[[queries]]
id = "settings"
kind = "status"
label = { en = "Settings" }
columns = [{ id = "port", label = { en = "Port" }, kind = "number" }]

[[actions]]
id = "create"
label = { en = "New" }
danger = true
confirm = { en = "Restarts the server." }
fields = [
  { id = "owner", kind = "choice", options_from = "units", chars = "A-Za-z0-9_", min = 1, max = 63, default = "postgres", label = { en = "Owner" } },
]
"#;

#[test]
fn names_ports_and_options_from_queries() {
    assert_eq!(errors(SOURCES), Vec::<String>::new());
    let m = Manifest::from_toml(SOURCES).unwrap();
    let owner = &m.actions[0].fields[0];
    for (value, ok) in [
        (json!("app"), true),
        (json!("any_role"), true),
        (json!("a b"), false),
        (json!(""), false),
    ] {
        assert_eq!(manifest::check_value(owner, &value).is_ok(), ok, "{value}");
    }
    for (path, ok) in [
        ("/var/log/postgresql/postgresql-17-main.log", true),
        ("postgresql.log", false),
        ("/var/log/../etc/shadow", false),
        ("/var//log", false),
        ("/var/log/", false),
        ("/var/log/a b.log", false),
    ] {
        assert_eq!(manifest::log_file(path), ok, "{path}");
    }
    for (from, to, expected) in [
        (
            "confirm = { en = \"Restarts the server.\" }",
            "confirm = { de = \"x\" }",
            "actions[0].confirm: needs an en entry",
        ),
        (
            "confirm = { en = \"Restarts the server.\" }",
            "confirm = { en = \"\"\"a\nb\"\"\" }",
            "actions[0].confirm.en: must be 1 to 200 characters",
        ),
        (
            "from = \"units\"",
            "from = \"nope\"",
            "services[0].from: no query is called \"nope\"",
        ),
        (
            "from = \"units\"",
            "from = \"settings\"",
            "services[0].from: must name a table query",
        ),
        (
            "[[services]]\nfrom = \"units\"",
            "[[services]]\nfile = \"/var/log/x.log\"",
            "services[0]: needs unit or from",
        ),
        (
            "[[logs]]\nfrom = \"sources\"",
            "[[logs]]\nfrom = \"sources\"\nunit = \"x.service\"",
            "logs[0]: needs exactly one of unit, file or from",
        ),
        (
            "file = { apt = \"/var/log/demo/demo.log\"",
            "file = { apt = \"var/log/x\"",
            "\"var/log/x\" is not an absolute file path",
        ),
        (
            "current = \"settings.port\"",
            "current = \"settings.nope\"",
            "ports[0].current: must be <status query>.<column>",
        ),
        (
            "current = \"settings.port\"",
            "current = \"units.unit\"",
            "ports[0].current: must be <status query>.<column>",
        ),
        (
            "options_from = \"units\"",
            "options_from = \"settings\"",
            "options_from: must name a table query",
        ),
        (
            "options_from = \"units\", chars = \"A-Za-z0-9_\", min = 1, max = 63,",
            "options_from = \"units\",",
            "a choice field with options_from needs chars and max",
        ),
        (
            "options_from = \"units\",",
            "options_from = \"units\", options = [{ value = \"a\", label = { en = \"A\" } }],",
            "takes options or options_from, not both",
        ),
        (
            "danger = true\n",
            "",
            "actions[0].confirm: only a danger = true action asks for confirmation",
        ),
        (
            "{ id = \"port\", label = { en = \"Port\" }, kind = \"number\" }",
            "{ id = \"port\", label = { en = \"Port\" } }",
            "ports[0].current: must name a number column",
        ),
        (
            "id = \"create\"\n",
            "id = \"create\"\non = \"units\"\n",
            "actions[0].on: \"units\" is shown through [[services]] or [[logs]], which have no buttons of their own",
        ),
        (
            "[[logs]]\nfrom = \"sources\"",
            "[[logs]]\nfrom = \"units\"",
            "logs[0].from: \"units\" already names [[services]]; one query names services or logs, not both",
        ),
    ] {
        assert!(SOURCES.contains(from), "{from:?}");
        let got = errors(&SOURCES.replacen(from, to, 1));
        assert!(
            got.iter().any(|e| e.contains(expected)),
            "{to:?}: expected {expected:?}, got {got:?}"
        );
    }
}

#[test]
fn manifest_subcommand_prints_canonical_json() {
    let redis = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins/redis");
    let out = Command::new(env!("CARGO_BIN_EXE_rokan-plugin"))
        .arg("manifest")
        .arg(&redis)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let tmp = tempfile::tempdir().unwrap();
    let archive = rokan_plugin::package::pack(&redis, tmp.path(), "redis", "1.0.0").unwrap();
    let packed = package::read(&std::fs::read(archive).unwrap()).unwrap();
    assert_eq!(out.stdout, packed.manifest_json);
}

#[test]
fn manifest_subcommand_fails_when_it_cannot_write() {
    let redis = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins/redis");
    // A pipe whose reading end is already closed: every write fails with EPIPE.
    let mut fds = [0; 2];
    assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
    unsafe { libc::close(fds[0]) };
    let closed = unsafe { <std::os::fd::OwnedFd as std::os::fd::FromRawFd>::from_raw_fd(fds[1]) };
    let out = Command::new(env!("CARGO_BIN_EXE_rokan-plugin"))
        .arg("manifest")
        .arg(&redis)
        .stdout(closed)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stderr).starts_with("stdout: "),
        "{:?}",
        out.stderr
    );
}

/// The contract cases run from committed `plugin.json` files, since a host without TOML runs them too: the one in
/// tests/api/package and one per case that brings its own manifest.
#[test]
fn contract_package_json_is_current() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let package = "tests/api/package";
    let mut pairs = vec![(
        package.to_owned(),
        format!("{package}/plugin.toml"),
        format!("{package}/plugin.json"),
    )];
    for entry in std::fs::read_dir(root.join("tests/api/cases")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if let Some(stem) = name.strip_suffix(".toml") {
            let toml = format!("tests/api/cases/{name}");
            pairs.push((toml.clone(), toml, format!("tests/api/cases/{stem}.plugin.json")));
        }
    }
    assert!(pairs.len() > 1);
    for (argument, toml, json) in pairs {
        let expected = manifest::canonical_json(&std::fs::read_to_string(root.join(&toml)).unwrap()).unwrap();
        assert!(
            std::fs::read(root.join(&json)).is_ok_and(|got| got == expected),
            "{json} is not current; run `rokan-plugin manifest {argument} > {json}`"
        );
    }
}

const OFFICIAL: &str = r#"
api = 1
id = "demo"
version = "1.0.0"
name = { en = "Demo" }
summary = { en = "A demo" }
description = { en = "First line.\nSecond line." }
author = "Rokan"
agent = "0.1.1"

[packages]
apt = ["demo-server"]
dnf = ["demo"]
pacman = ["demo"]

[[services]]
unit = { apt = "demo-server.service", dnf = "demo.service", pacman = "demo.service" }

[[services]]
from = "units"

[[queries]]
id = "units"
label = { en = "Units" }
columns = [{ id = "unit", label = { en = "Unit" }, chars = "a-z", max = 9 }]

[[sources]]
manager = "apt"
url = "https://packages.example.com/deb"
suite = "{release}-demo"
component = "main"
key = "keys/deb.asc"
packages = ["demo-{version}"]
take = ["demo-{version}", "demo-{version}-*", "libdemo5"]
pin = "6:{version}.*"
releases = { bookworm = ["18", "17"], trixie = ["18"] }

[[sources]]
manager = "dnf"
url = "https://download.example.com/{version}/rhel-{release}-$basearch"
key = "rpm.asc"
signed_metadata = true
packages = ["demo{version}-server", "demo{version}"]
take = ["demo{version}*"]
services = ["demo-{version}.service"]
releases = { "9" = ["9.6", "18"] }
"#;

const LOCAL: &str = r#"
api = 1
id = "demo"
version = "1.0.0"
name = { en = "Demo" }
summary = { en = "A demo" }
author = "Rokan"
agent = "0.1.1"
themes = ["mocha.json", "latte.json"]

[[commands]]
name = { en = "Running containers" }
command = "docker ps"
"#;

const NOT_IN_SCHEMA: [&str; 5] = [
    "sources: \"apt\" appears twice",
    "sources[0].manager: [packages] has no apt",
    "example.com/$basearch",
    "sources[1].key: paths are relative",
    "First\\tline.",
];

#[test]
fn new_fields_need_the_agent_that_knows_them() {
    let old = OFFICIAL.replace("0.1.1", "0.1.0");
    let errors = Manifest::from_toml(&old).unwrap().validate();
    let known = |field| format!("agent: must be at least 0.1.1, because older versions do not know {field}");
    assert_eq!(errors, ["description", "sources"].map(known));
    let errors = Manifest::from_toml(&LOCAL.replace("0.1.1", "0.0.9"))
        .unwrap()
        .validate();
    assert_eq!(errors, ["themes", "commands"].map(known));
}

fn refused(base: &str, cases: &[(&str, &str, &str)]) {
    let schema = Path::new(env!("CARGO_MANIFEST_DIR")).join("../schema/plugin.schema.json");
    let schema = serde_json::from_slice(&std::fs::read(schema).unwrap()).unwrap();
    let schema = jsonschema::validator_for(&schema).unwrap();
    let accepted =
        |toml: &str| schema.is_valid(&serde_json::from_slice(&manifest::canonical_json(toml).unwrap()).unwrap());
    assert!(accepted(base));
    for (from, to, expected) in cases {
        assert!(base.contains(from), "{from:?} is not in the base manifest");
        let broken = base.replacen(from, to, 1);
        if !NOT_IN_SCHEMA.iter().any(|rule| expected == rule || to.contains(rule)) {
            assert!(!accepted(&broken), "the schema accepts {to:?}");
        }
        let got = errors(&broken);
        assert!(
            got.iter().any(|e| e.contains(expected)),
            "{to:?}: expected {expected:?}, got {got:?}"
        );
    }
}

#[test]
fn official_sources() {
    assert_eq!(errors(OFFICIAL), Vec::<String>::new());
    let m = Manifest::from_toml(OFFICIAL).unwrap();
    assert!(!m.is_local());
    assert!(m.repository("pacman").is_none());
    let (apt, dnf) = (m.repository("apt").unwrap(), m.repository("dnf").unwrap());
    assert!(!apt.signed_metadata && dnf.signed_metadata);
    assert_eq!(
        Repository::fill(&dnf.url, "18", "9"),
        "https://download.example.com/18/rhel-9-$basearch"
    );
    for (manager, version, packages, units) in [
        ("apt", None, &["demo-server"][..], &["demo-server.service"][..]),
        ("apt", Some("18"), &["demo-18"], &["demo-server.service"]),
        ("dnf", None, &["demo"], &["demo.service"]),
        (
            "dnf",
            Some("9.5"),
            &["demo9.5-server", "demo9.5"],
            &["demo-9.5.service"],
        ),
        ("pacman", None, &["demo"], &["demo.service"]),
        ("", None, &[], &[]),
    ] {
        assert_eq!(m.install_packages(manager, version), packages, "{manager} {version:?}");
        assert_eq!(m.units(manager, version), units, "{manager} {version:?}");
    }
}

#[test]
fn every_source_rule_has_an_error() {
    let many = |n: usize| format!("[{}]", (0..n).map(|i| format!("\"p{i}\",")).collect::<String>());
    let long = format!("url = \"https://example.com/{}\"", "a".repeat(181));
    refused(
        OFFICIAL,
        &[
            (
                "manager = \"apt\"",
                "manager = \"pacman\"",
                "sources[0].manager: \"pacman\" is not one of [\"apt\", \"dnf\"]",
            ),
            (
                "manager = \"dnf\"",
                "manager = \"apt\"",
                "sources: \"apt\" appears twice",
            ),
            (
                "apt = [\"demo-server\"]\n",
                "",
                "sources[0].manager: [packages] has no apt",
            ),
            ("suite = \"{release}-demo\"\n", "", "sources[0].suite: apt needs it"),
            ("component = \"main\"\n", "", "sources[0].component: apt needs it"),
            (
                "key = \"rpm.asc\"",
                "key = \"rpm.asc\"\nsuite = \"x\"",
                "sources[1].suite: only for apt",
            ),
            (
                "key = \"rpm.asc\"",
                "key = \"rpm.asc\"\ncomponent = \"x\"",
                "sources[1].component: only for apt",
            ),
            (
                "key = \"rpm.asc\"",
                "key = \"rpm.asc\"\npin = \"1\"",
                "sources[1].pin: only for apt",
            ),
            (
                "component = \"main\"",
                "component = \"main\"\nsigned_metadata = true",
                "sources[0].signed_metadata: only for dnf",
            ),
            (
                "\"https://packages",
                "\"http://packages",
                "sources[0].url: must start with",
            ),
            (
                "\"https://packages.example.com/deb\"",
                "\"https:///deb\"",
                "sources[0].url: must start with",
            ),
            ("example.com/deb\"", "example.com/de b\"", "sources[0].url: must be"),
            ("example.com/deb\"", "example.com/deb\\n\"", "sources[0].url: must be"),
            (
                "example.com/deb\"",
                "example.com/$basearch\"",
                "sources[0].url: must be",
            ),
            ("$basearch", "$arch", "sources[1].url: must be"),
            ("$basearch", "{arch}", "sources[1].url: must be"),
            (
                "url = \"https://packages.example.com/deb\"",
                &long,
                "sources[0].url: must be",
            ),
            ("{release}-demo", "{Release}", "sources[0].suite: \"{Release}\" must be"),
            ("\"main\"", "\"\"", "sources[0].component: \"\" must be"),
            ("\"libdemo5\"", "\"lib demo\"", "sources[0].take: \"lib demo\" must be"),
            (
                "take = [\"demo{version}*\"]",
                "take = []",
                "sources[1].take: must have 1 to 32 entries",
            ),
            (
                "take = [\"demo{version}*\"]",
                &format!("take = {}", many(33)),
                "sources[1].take: must have 1 to 32 entries",
            ),
            (
                "packages = [\"demo-{version}\"]",
                "packages = []",
                "sources[0].packages: must have 1 to 32 entries",
            ),
            (
                "packages = [\"demo-{version}\"]",
                "packages = [\"demo-*\"]",
                "sources[0].packages: \"demo-*\" is not a package name",
            ),
            (
                "packages = [\"demo-{version}\"]",
                "packages = [\"demo-{release}\"]",
                "sources[0].packages: \"demo-{release}\" is not a package name",
            ),
            (
                "\"6:{version}.*\"",
                "\"6 {version}\"",
                "sources[0].pin: \"6 {version}\" must be",
            ),
            (
                "\"demo-{version}.service\"",
                "\"demo-{version}\"",
                "sources[1].services: \"demo-{version}\" is not a systemd service name",
            ),
            (
                "services = [\"demo-{version}.service\"]",
                &format!("services = {}", many(9)),
                "sources[1].services: at most 8",
            ),
            ("\"rpm.asc\"", "\"../rpm.asc\"", "sources[1].key: paths are relative"),
            (
                "releases = { \"9\" = [\"9.6\", \"18\"] }",
                "releases = {}",
                "sources[1].releases: must have at least one entry",
            ),
            (
                "[\"9.6\", \"18\"]",
                "[]",
                "sources[1].releases.9: must have at least one entry",
            ),
            (
                "[\"9.6\", \"18\"]",
                "[\"18\", \"18\"]",
                "sources[1].releases.9: \"18\" appears twice",
            ),
            (
                "[\"9.6\", \"18\"]",
                "[\"18-rc1\"]",
                "sources[1].releases.9: \"18-rc1\" must be",
            ),
            ("[\"9.6\", \"18\"]", "[\"..\"]", "sources[1].releases.9: \"..\" must be"),
            ("trixie =", "Trixie =", "sources[0].releases: \"Trixie\" must be"),
            (
                "First line.",
                "First\\tline.",
                "description.en: must be 1 to 2000 characters without control characters other than newlines",
            ),
            ("First line.", &"a".repeat(2000), "description.en: must be 1 to 2000"),
            (
                "description = { en",
                "description = { de",
                "description: needs an en entry",
            ),
        ],
    );
}

#[test]
fn local_plugins() {
    assert_eq!(errors(LOCAL), Vec::<String>::new());
    assert!(Manifest::from_toml(LOCAL).unwrap().is_local());
    let list = |name: &str, n: usize, item: &dyn Fn(usize) -> String| {
        format!("{name} = [{}]", (0..n).map(item).collect::<Vec<_>>().join(","))
    };
    let themes = list("themes", 33, &|i| format!("\"t{i}.json\""));
    let commands = "[[commands]]\nname = { en = \"A\" }\ncommand = \"a\"\n".repeat(64) + "[[commands]]";
    let long = format!("\"{}\"", "a".repeat(1001));
    refused(
        LOCAL,
        &[
            (
                "themes = [\"mocha.json\", \"latte.json\"]",
                &themes,
                "themes: at most 32",
            ),
            (
                "\"latte.json\"",
                "\"mocha.json\"",
                "themes: \"mocha.json\" appears twice",
            ),
            ("\"latte.json\"", "\"a/latte.json\"", "themes: \"a/latte.json\" must be"),
            ("\"latte.json\"", "\"latte.toml\"", "themes: \"latte.toml\" must be"),
            ("[[commands]]", &commands, "commands: at most 64"),
            ("\"docker ps\"", "\"a\\nb\"", "commands[0].command: must be 1 to 1000"),
            ("\"docker ps\"", "\"\"", "commands[0].command: must be 1 to 1000"),
            ("\"docker ps\"", &long, "commands[0].command: must be 1 to 1000"),
            (
                "{ en = \"Running containers\" }",
                "{ de = \"x\" }",
                "commands[0].name: needs an en entry",
            ),
        ],
    );
    let label = "label = { en = \"A\" }";
    for (field, toml) in [
        ("requires", "requires = [\"docker\"]\n[[commands]]".to_owned()),
        ("permissions", "permissions = [\"docker\"]\n[[commands]]".to_owned()),
        ("packages", "[packages]\napt = []\n[[commands]]".to_owned()),
        (
            "services",
            "[[services]]\nunit = \"a.service\"\n[[commands]]".to_owned(),
        ),
        (
            "ports",
            format!("[[ports]]\nport = 1\nprotocol = \"tcp\"\n{label}\n[[commands]]"),
        ),
        ("logs", "[[logs]]\nunit = \"a.service\"\n[[commands]]".to_owned()),
        (
            "queries",
            format!(
                "[[queries]]\nid = \"a\"\nkind = \"status\"\n{label}\ncolumns = [{{ id = \"a\", {label} }}]\n[[commands]]"
            ),
        ),
        ("actions", format!("[[actions]]\nid = \"a\"\n{label}\n[[commands]]")),
        (
            "sources",
            format!(
                "[[sources]]{}\n[[commands]]",
                OFFICIAL.rsplit("[[sources]]").next().unwrap()
            ),
        ),
    ] {
        let expected = format!("{field}: a plugin with themes or commands runs on this computer");
        refused(LOCAL, &[("[[commands]]", &toml, &expected)]);
    }
}
