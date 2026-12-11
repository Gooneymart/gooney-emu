use std::env;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn run(
    hdl_project_arg: &str,
    build_bridge: bool,
    binary: Option<&str>,
) -> Result<(), Box<dyn Error>> {
    let root = workspace_root()?;
    let hdl_project = resolve_path(&root, hdl_project_arg);
    let obj_dir = env::var_os("GOONEY_SIM_LIB_DIR")
        .map(PathBuf::from)
        .map(|path| {
            if path.is_absolute() {
                path
            } else {
                root.join(path)
            }
        })
        .unwrap_or_else(|| hdl_project.join("sim/obj_dir"));
    let mut failures = Vec::new();

    println!("GOONEY FPGA VALIDATION PREFLIGHT");
    println!("Workspace: {}", root.display());
    println!("HDL project: {}", hdl_project.display());
    println!("Verilator object directory: {}", obj_dir.display());

    for tool in ["cargo", "make", "verilator"] {
        match version(tool) {
            Ok(version) => println!("{tool}: {version}"),
            Err(error) => failures.push(error),
        }
    }

    let makefile = hdl_project.join("Makefile");
    if !makefile.is_file() {
        failures.push(format!("HDL Makefile not found at {}", makefile.display()));
    } else if fs_read(&makefile)
        .map(|contents| !contents.contains("sim_bridge"))
        .unwrap_or(true)
    {
        failures.push(format!(
            "HDL Makefile does not declare or mention the sim_bridge target: {}",
            makefile.display()
        ));
    }

    if build_bridge {
        println!("\nBuilding the native bridge with `make sim_bridge`...");
        match Command::new("make")
            .arg("sim_bridge")
            .current_dir(&hdl_project)
            .status()
        {
            Ok(status) if status.success() => println!("Bridge build: PASS"),
            Ok(status) => failures.push(format!("make sim_bridge failed with status {status}")),
            Err(error) => failures.push(format!("could not start make sim_bridge: {error}")),
        }
    }

    let bridge = obj_dir.join("libgooney_sim.so");
    if bridge.is_file() {
        println!("Native simulator bridge: {}", bridge.display());
    } else {
        failures.push(format!(
            "required simulator bridge missing: {} (build the adapter with `make sim_bridge` or set GOONEY_SIM_LIB_DIR)",
            bridge.display()
        ));
    }

    if failures.is_empty() {
        println!("\nBuilding gooney-tui verifies the bridge symbols link...");
        match Command::new("cargo")
            .args(["build", "-p", "gooney-tui"])
            .env("GOONEY_SIM_LIB_DIR", &obj_dir)
            .current_dir(&root)
            .status()
        {
            Ok(status) if status.success() => println!("gooney-tui native link: PASS"),
            Ok(status) => failures.push(format!(
                "gooney-tui bridge link failed with status {status}"
            )),
            Err(error) => failures.push(format!(
                "could not start cargo build for gooney-tui: {error}"
            )),
        }
    }

    if failures.is_empty() {
        if let Some(binary) = binary {
            let binary_path = resolve_path(&root, binary);
            println!("\nChecking firmware image through gooney-tui preflight...");
            match Command::new("cargo")
                .args([
                    "run",
                    "--quiet",
                    "-p",
                    "gooney-tui",
                    "--",
                    "preflight",
                    "--binary",
                ])
                .arg(&binary_path)
                .env("GOONEY_SIM_LIB_DIR", &obj_dir)
                .current_dir(&root)
                .status()
            {
                Ok(status) if status.success() => println!("Firmware/oracle preflight: PASS"),
                Ok(status) => failures.push(format!(
                    "gooney-tui firmware preflight failed with status {status}"
                )),
                Err(error) => {
                    failures.push(format!("could not start gooney-tui preflight: {error}"))
                }
            }
        }
    }

    if failures.is_empty() {
        println!("\nPREFLIGHT PASS: tools, bridge archives, and requested checks are ready.");
        println!("This does not establish correct RTL behavior or replace co-simulation.");
        Ok(())
    } else {
        eprintln!("\nPreflight found {} issue(s):", failures.len());
        for failure in &failures {
            eprintln!("- {failure}");
        }
        Err("environment is not ready for the requested HDL validation".into())
    }
}

fn workspace_root() -> Result<PathBuf, Box<dyn Error>> {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    Ok(manifest_dir
        .parent()
        .and_then(Path::parent)
        .ok_or("could not locate workspace root from gooney-fpga manifest")?
        .to_path_buf())
}

fn resolve_path(root: &Path, path: &str) -> PathBuf {
    let path = Path::new(path);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    }
}

fn version(tool: &str) -> Result<String, String> {
    let output = Command::new(tool)
        .arg("--version")
        .output()
        .map_err(|error| format!("required tool '{tool}' is unavailable: {error}"))?;
    if !output.status.success() {
        return Err(format!("'{tool} --version' exited with {}", output.status));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let version = text.lines().next().unwrap_or("version output unavailable");
    Ok(version.to_owned())
}

fn fs_read(path: &Path) -> Result<String, std::io::Error> {
    std::fs::read_to_string(path)
}
