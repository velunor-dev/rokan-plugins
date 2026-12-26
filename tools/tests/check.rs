//! `check` on whole plugin directories: the repository's plugins, then one broken variant per script and icon rule.

use rokan_plugin::check::check;
use std::path::Path;

const MANIFEST: &str = r#"
api = 1
id = "demo"
version = "1.0.0"
name = { en = "Demo" }
summary = { en = "A demo" }
author = "Rokan"
agent = "0.1.0"

[[queries]]
id = "items"
label = { en = "Items" }
columns = [{ id = "name", label = { en = "Name" }, chars = "a-z", max = 8, ui = { format = "upper" } }]

[[actions]]
id = "create"
on = "items"
label = { en = "New" }
fields = [
  { id = "flag", kind = "bool", label = { en = "Flag" } },
  { id = "name", kind = "text", chars = "a-z", max = 8, label = { en = "Name" }, ui = { visible = "shown" } },
]
"#;

const SERVER: &str = r#"
export const queries = { items: () => [] };
export const actions = { create(ctx, args) {} };
export function install(ctx) {}
"#;

const UI: &str = r#"
export const upper = (row) => row.name.toUpperCase();
export function shown(form) {
  return form.flag;
}
"#;

fn plugin(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in [("plugin.toml", MANIFEST), ("server.js", SERVER), ("ui.js", UI)]
        .iter()
        .chain(files)
    {
        if text.is_empty() {
            let _ = std::fs::remove_file(dir.path().join(name));
        } else {
            std::fs::create_dir_all(dir.path().join(name).parent().unwrap()).unwrap();
            std::fs::write(dir.path().join(name), text).unwrap();
        }
    }
    dir
}

fn errors(files: &[(&str, &str)]) -> Vec<String> {
    let dir = plugin(files);
    check(dir.path()).err().unwrap_or_default()
}

#[test]
fn repository_plugins_pass() {
    let plugins = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins");
    for entry in std::fs::read_dir(plugins).unwrap() {
        let dir = entry.unwrap().path();
        if dir.is_dir() {
            assert_eq!(check(&dir).err(), None, "{}", dir.display());
        }
    }
}

#[test]
fn base_passes() {
    assert_eq!(errors(&[]), Vec::<String>::new());
}

#[test]
fn script_and_icon_rules() {
    let cases: &[(&[(&str, &str)], &str)] = &[
        (
            &[("server.js", "")],
            "server.js: missing; every query and action calls a function it exports",
        ),
        (
            &[(
                "server.js",
                "export const queries = { items() {} };\nexport const actions = {};",
            )],
            "server.js: plugin.toml declares actions \"create\" but actions.create is not a function",
        ),
        (
            &[("server.js", "export const queries = { items() {} };")],
            "server.js: plugin.toml declares actions but server.js does not export actions",
        ),
        (
            &[(
                "server.js",
                "export const queries = { items() {} };\nexport const actions = Object.create({ create() {} });",
            )],
            "server.js: plugin.toml declares actions \"create\" but actions.create is not a function",
        ),
        (
            &[(
                "server.js",
                &SERVER.replace("items: () => []", "items: () => [], extra() {}"),
            )],
            "server.js: queries.extra has no matching [[queries]] in plugin.toml",
        ),
        (
            &[("server.js", &SERVER.replace("function install", "function setup"))],
            "unexpected export \"setup\"",
        ),
        (
            &[("server.js", &format!("{SERVER}export const helper = 1;"))],
            "unexpected export \"helper\"",
        ),
        (
            &[("server.js", &format!("{SERVER}export default {{}};"))],
            "unexpected export \"default\"",
        ),
        (
            &[("server.js", &format!("rokan.exec('id');\n{SERVER}"))],
            "server.js:1: rokan.exec was called while server.js was loading",
        ),
        (&[("server.js", "export const queries = {")], "server.js:1: SyntaxError"),
        (
            &[("server.js", &format!("for (;;) {{}}\n{SERVER}"))],
            "server.js: took longer than 1 s",
        ),
        (
            &[(
                "server.js",
                &format!("import {{ x }} from './lib/helper.js';\n{SERVER}"),
            )],
            "cannot import \"lib/helper.js\"",
        ),
        (
            &[
                (".generated/helper.js", "export const x = 1;"),
                (
                    "server.js",
                    &format!("import {{ x }} from './.generated/helper.js';\n{SERVER}"),
                ),
            ],
            "cannot import \".generated/helper.js\": pack leaves it out of the package",
        ),
        (
            &[("server.js", &format!("import os from 'os';\n{SERVER}"))],
            "cannot import \"os\": imports are relative paths to .js files inside the package",
        ),
        (
            &[("server.js", &format!("eval('1');\n{SERVER}"))],
            "ReferenceError: eval is not defined",
        ),
        (
            &[("ui.js", "")],
            "ui.js: missing; plugin.toml queries[0].columns[0].ui.format names \"upper\"",
        ),
        (
            &[("ui.js", "export const upper = () => '';")],
            "names \"shown\", which ui.js does not export",
        ),
        (
            &[("ui.js", &format!("{UI}export function extra() {{}}"))],
            "ui.js: extra is not named anywhere",
        ),
        (
            &[("ui.js", &format!("{UI}export const limit = 3;"))],
            "ui.js: export \"limit\" is not a function",
        ),
        (
            &[("ui.js", &UI.replace("return form.flag", "return 'yes'"))],
            "ui.js: shown (actions \"create\", field \"name\", visible): must return a boolean",
        ),
        (
            &[("ui.js", &UI.replace("return form.flag", "return form.missing.x"))],
            "ui.js:4: TypeError: cannot read property 'x' of undefined",
        ),
        (
            &[("ui.js", &UI.replace("return form.flag", "for (;;) {}"))],
            "field \"name\", visible): took longer than 1 s",
        ),
        (
            &[("ui.js", &format!("rokan.log('x');\n{UI}"))],
            "ReferenceError: rokan is not defined",
        ),
        (
            &[("icon.svg", "<svg><path fill=\"#ff0000\" d=\"M0 0\"/></svg>")],
            "icon.svg: fill=\"#ff0000\"; draw with currentColor or none",
        ),
        (
            &[("icon.svg", "<svg><script>alert(1)</script></svg>")],
            "icon.svg: <script is not allowed",
        ),
        (
            &[("icon.svg", "<svg><image href=\"https://example.com/x.png\"/></svg>")],
            "icon.svg: href= is not allowed",
        ),
        (
            &[("plugin.json", "{}")],
            "plugin.json: pack writes it from plugin.toml; remove it",
        ),
    ];
    for (files, expected) in cases {
        let got = errors(files);
        assert!(
            got.iter().any(|e| e.contains(expected)),
            "{:?}: expected {expected:?}, got {got:?}",
            files[0].0
        );
    }
}

#[test]
fn manifest_only_plugin_needs_no_scripts() {
    let manifest = MANIFEST.split("[[queries]]").next().unwrap();
    assert_eq!(
        errors(&[("plugin.toml", manifest), ("server.js", ""), ("ui.js", "")]),
        Vec::<String>::new()
    );
}

#[test]
fn entry_files_are_found_by_their_exact_name() {
    let got = errors(&[("server.js", ""), ("Server.js", SERVER)]);
    assert!(got.iter().any(|e| e.starts_with("server.js: missing")), "{got:?}");
}

#[test]
fn manifest_errors_show_no_control_characters() {
    let toml = format!("{MANIFEST}\"\\u001b[2J\\u0007x\" = 1\n");
    let errors = errors(&[("plugin.toml", &toml)]);
    assert!(!errors.is_empty());
    for e in &errors {
        assert!(!e.contains(|c: char| c.is_control() && c != '\n'), "{e:?}");
    }
}
