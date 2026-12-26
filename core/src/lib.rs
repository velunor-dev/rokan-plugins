//! The plugin format and engine shared by the developer tool (`rokan-plugin`) and the Rokan agent: the manifest,
//! the package archive and the call rules by default; the parent side of a script call (`call::call`) with feature
//! `runner`; the QuickJS engine and the `__js` child process with feature `engine`. A host starts the engine as
//! `<program> __js` and has that program call `child_main`, which exists in every build so that hosts need no `cfg`
//! for it; without `engine` it refuses. `toml` adds reading `plugin.toml` and writing `plugin.json`.

use std::process::ExitCode;

pub mod call;
#[cfg(feature = "engine")]
pub mod child;
#[cfg(feature = "engine")]
pub mod engine;
pub mod manifest;
pub mod package;

/// The `__js` child process: runs the request on stdin and exits.
pub fn child_main() -> ExitCode {
    #[cfg(feature = "engine")]
    return child::main();
    #[cfg(not(feature = "engine"))]
    {
        eprintln!("this build has no script engine");
        ExitCode::from(2)
    }
}
