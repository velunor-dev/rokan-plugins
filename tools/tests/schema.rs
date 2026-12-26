//! schema/plugin.schema.json agrees with the tool on the repository's plugins and on a few broken manifests.

use serde_json::Value;
use std::path::Path;

fn schema() -> jsonschema::Validator {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../schema/plugin.schema.json");
    let schema: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert!(jsonschema::meta::is_valid(&schema));
    jsonschema::validator_for(&schema).unwrap()
}

fn json(toml: &str) -> Value {
    serde_json::from_slice(&rokan_plugin_core::manifest::canonical_json(toml).unwrap()).unwrap()
}

#[test]
fn repository_plugins_match_the_schema() {
    let validator = schema();
    let plugins = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins");
    for entry in std::fs::read_dir(plugins).unwrap() {
        let toml = std::fs::read_to_string(entry.unwrap().path().join("plugin.toml")).unwrap();
        let errors: Vec<_> = validator.iter_errors(&json(&toml)).map(|e| e.to_string()).collect();
        assert!(errors.is_empty(), "{errors:?}");
    }
}

#[test]
fn schema_rejects_what_the_tool_rejects() {
    let validator = schema();
    let read = |id: &str| {
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../plugins/{id}/plugin.toml")))
            .unwrap()
    };
    let (postgresql, redis) = (read("postgresql"), read("redis"));
    for (toml, from, to) in [
        (&postgresql, "id = \"postgresql\"", "id = \"PostgreSQL\""),
        (&postgresql, "version = \"", "version = \"v"),
        (&postgresql, "agent = \"0.1.0\"", "agent = \"0.1.0\"\nlicence = \"MIT\""),
        (
            &redis,
            "unit = { apt = \"redis-server.service\"",
            "unit = { apt = \"redis-server\"",
        ),
        (&postgresql, "port = 5432", "port = 0"),
        (
            &postgresql,
            "kind = \"secret\", min = 8, max = 128, label = { en = \"Password\"",
            "kind = \"secret\", label = { en = \"Password\"",
        ),
        (&postgresql, "kind = \"bytes\"", "kind = \"size\""),
        (
            &postgresql,
            "{ id = \"name\", kind = \"text\", chars = \"a-z0-9_\"",
            "{ id = \"row\", kind = \"text\", chars = \"a-z0-9_\"",
        ),
        (&redis, "min = 1, max = 65535", "min = 1, max = 9007199254740992"),
    ] {
        assert!(toml.contains(from), "{from:?}");
        let broken = toml.replacen(from, to, 1);
        assert!(!validator.is_valid(&json(&broken)), "the schema accepts {to:?}");
        let tool = rokan_plugin_core::manifest::Manifest::from_toml(&broken).map(|m| m.validate());
        assert!(!matches!(tool, Ok(ref e) if e.is_empty()), "the tool accepts {to:?}");
    }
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
file = "/var/log/demo.log"

[[ports]]
port = 80
protocol = "tcp"
label = { en = "Web" }
current = "settings.port"

[[queries]]
id = "units"
label = { en = "Units" }
columns = [{ id = "unit", label = { en = "Unit" }, chars = "a-z.@-", max = 64 }]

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
fields = [{ id = "owner", kind = "choice", options_from = "units", chars = "a-z", max = 8, label = { en = "Owner" } }]
"#;

#[test]
fn schema_and_tool_agree_on_the_number_of_columns() {
    let validator = schema();
    let more = |id: &str, count: usize| {
        let extra: String = (1..count)
            .map(|i| format!(", {{ id = \"c{i}\", label = {{ en = \"C\" }} }}"))
            .collect();
        let from = match id {
            "units" => "chars = \"a-z.@-\", max = 64 }",
            _ => "label = { en = \"Port\" }, kind = \"number\" }",
        };
        assert!(SOURCES.contains(from));
        SOURCES.replacen(from, &format!("{from}{extra}"), 1)
    };
    for (id, count, valid) in [
        ("units", 8, true),
        ("units", 9, false),
        ("settings", 16, true),
        ("settings", 17, false),
    ] {
        let toml = more(id, count);
        assert_eq!(validator.is_valid(&json(&toml)), valid, "the schema, {count} in {id}");
        let tool = rokan_plugin_core::manifest::Manifest::from_toml(&toml)
            .unwrap()
            .validate();
        assert_eq!(tool.is_empty(), valid, "the tool, {count} in {id}: {tool:?}");
    }
}

#[test]
fn schema_and_tool_agree_on_names_ports_and_options_from() {
    let validator = schema();
    let errors: Vec<_> = validator.iter_errors(&json(SOURCES)).map(|e| e.to_string()).collect();
    assert!(errors.is_empty(), "{errors:?}");
    assert!(
        rokan_plugin_core::manifest::Manifest::from_toml(SOURCES)
            .unwrap()
            .validate()
            .is_empty()
    );
    for (from, to) in [
        ("file = \"/var/log/demo.log\"", "file = \"demo.log\""),
        ("file = \"/var/log/demo.log\"", "file = \"/var/log/./demo.log\""),
        ("file = \"/var/log/demo.log\"", "file = \"/var/log/../demo.log\""),
        ("danger = true\n", ""),
        ("danger = true\n", "danger = false\n"),
        ("from = \"units\"\n", "from = \"units\"\nunit = \"a.service\"\n"),
        (
            "[[services]]\nfrom = \"units\"",
            "[[services]]\nfile = \"/var/log/x.log\"",
        ),
        ("current = \"settings.port\"", "current = \"port\""),
        (
            "options_from = \"units\", chars = \"a-z\", max = 8,",
            "options_from = \"units\",",
        ),
        (
            "options_from = \"units\",",
            "options_from = \"units\", options = [{ value = \"a\", label = { en = \"A\" } }],",
        ),
    ] {
        assert!(SOURCES.contains(from), "{from:?}");
        let broken = SOURCES.replacen(from, to, 1);
        assert!(!validator.is_valid(&json(&broken)), "the schema accepts {to:?}");
        let tool = rokan_plugin_core::manifest::Manifest::from_toml(&broken).map(|m| m.validate());
        assert!(!matches!(tool, Ok(ref e) if e.is_empty()), "the tool accepts {to:?}");
    }
}
