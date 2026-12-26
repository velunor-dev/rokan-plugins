//! The engine process for the contract cases (`tests/contract.rs`), started as `contract-child __js`.

use std::process::ExitCode;

fn main() -> ExitCode {
    rokan_plugin_core::child_main()
}
