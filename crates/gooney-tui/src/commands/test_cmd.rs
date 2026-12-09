use std::error::Error;
use std::path::Path;
use std::process::Command;

/// Run the gooney-core software-model test suite. This deliberately does not
/// claim to validate HDL.
pub fn execute() -> Result<(), Box<dyn Error>> {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .ok_or("could not locate workspace root from gooney-tui manifest")?;

    println!("Running software-only gooney-core tests (not HDL validation).");
    let status = Command::new("cargo")
        .args(["test", "-p", "gooney-core"])
        .current_dir(workspace_root)
        .status()?;

    if !status.success() {
        return Err(format!("gooney-core tests failed with status {status}").into());
    }

    println!("PASS: gooney-core software-model tests completed.");
    Ok(())
}
