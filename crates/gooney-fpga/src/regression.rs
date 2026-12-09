use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug)]
struct RegressionCase {
    image: PathBuf,
    isa: String,
    initial_state: String,
    exit: String,
    tags: String,
    steps: usize,
}

pub fn run_regression(
    directory: Option<&str>,
    manifest: Option<&str>,
    default_steps: usize,
) -> Result<(), Box<dyn Error>> {
    if default_steps == 0 {
        return Err("default RTL cycle limit must be greater than zero".into());
    }

    let root = workspace_root()?;
    let cases = if let Some(manifest_path) = manifest {
        read_manifest(&root, manifest_path)?
    } else {
        let directory = directory.unwrap_or("tests/compliance");
        discover_images(&root, directory, default_steps)?
    };

    if cases.is_empty() {
        return Err("regression contains no firmware images".into());
    }

    println!(
        "Gooney HDL co-simulation regression: {} case(s)",
        cases.len()
    );
    let mut passed = 0usize;
    let mut failed = 0usize;

    for (index, case) in cases.iter().enumerate() {
        println!(
            "\n[{}/{}] {} | ISA={} | initial={} | exit={} | tags={} | cycle_limit={}",
            index + 1,
            cases.len(),
            case.image.display(),
            case.isa,
            case.initial_state,
            case.exit,
            if case.tags.is_empty() {
                "-"
            } else {
                &case.tags
            },
            case.steps
        );

        let preflight_ok = match run_tui(
            &root,
            &[
                "preflight".to_owned(),
                "--binary".to_owned(),
                case.image.display().to_string(),
            ],
        ) {
            Ok(status) => status.success(),
            Err(error) => {
                eprintln!("Could not start gooney-tui preflight: {error}");
                false
            }
        };

        let case_passed = if !preflight_ok {
            println!("[FAIL] software image preflight failed; cosimulation skipped");
            false
        } else {
            match run_tui(
                &root,
                &[
                    "cosim".to_owned(),
                    "--binary".to_owned(),
                    case.image.display().to_string(),
                    "--steps".to_owned(),
                    case.steps.to_string(),
                ],
            ) {
                Ok(status) if status.success() => true,
                Ok(_) => false,
                Err(error) => {
                    eprintln!("Could not start gooney-tui cosim: {error}");
                    false
                }
            }
        };

        if case_passed {
            println!("[PASS] {}", case.image.display());
            passed += 1;
        } else {
            println!("[FAIL] {}", case.image.display());
            failed += 1;
        }
    }

    println!(
        "\nRegression summary: {passed} passed, {failed} failed, {} total",
        cases.len()
    );
    if failed > 0 {
        return Err(format!("{failed} regression case(s) failed or were incomplete").into());
    }

    Ok(())
}

fn workspace_root() -> Result<PathBuf, Box<dyn Error>> {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    Ok(manifest_dir
        .parent()
        .and_then(Path::parent)
        .ok_or("could not locate workspace root from gooney-fpga manifest")?
        .to_path_buf())
}

fn discover_images(
    root: &Path,
    directory: &str,
    steps: usize,
) -> Result<Vec<RegressionCase>, Box<dyn Error>> {
    let dir = resolve_path(root, directory)?;
    if !dir.is_dir() {
        return Err(format!("regression directory does not exist: {}", dir.display()).into());
    }

    let mut images = fs::read_dir(&dir)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && path.extension().is_some_and(|ext| ext == "bin"))
        .collect::<Vec<_>>();
    images.sort();
    if images.is_empty() {
        return Err(format!("no .bin images found in {}", dir.display()).into());
    }

    images
        .into_iter()
        .map(|image| {
            Ok(RegressionCase {
                image: image.canonicalize()?,
                isa: "RV64I".into(),
                initial_state: "zeroed".into(),
                exit: "sentinel".into(),
                tags: String::new(),
                steps,
            })
        })
        .collect()
}

/// Manifest v1 is intentionally simple CSV without quoted fields:
/// image,isa,initial_state,exit,tags,steps
fn read_manifest(root: &Path, manifest_path: &str) -> Result<Vec<RegressionCase>, Box<dyn Error>> {
    let path = resolve_path(root, manifest_path)?;
    let text = fs::read_to_string(&path)?;
    let mut lines = text.lines().enumerate().filter_map(|(index, line)| {
        let line = line.trim();
        (!line.is_empty() && !line.starts_with('#')).then_some((index + 1, line))
    });

    let (header_line, header) = lines.next().ok_or("regression manifest is empty")?;
    if header != "image,isa,initial_state,exit,tags,steps" {
        return Err(format!(
            "{}:{header_line}: expected header image,isa,initial_state,exit,tags,steps",
            path.display()
        )
        .into());
    }

    let manifest_dir = path.parent().unwrap_or(root);
    let mut cases = Vec::new();
    for (line_number, line) in lines {
        let fields = line.split(',').map(str::trim).collect::<Vec<_>>();
        if fields.len() != 6 {
            return Err(format!(
                "{}:{line_number}: expected 6 comma-separated fields, got {}",
                path.display(),
                fields.len()
            )
            .into());
        }
        if [fields[0], fields[1], fields[2], fields[3], fields[5]]
            .iter()
            .any(|field| field.is_empty())
        {
            return Err(format!(
                "{}:{line_number}: image, isa, initial_state, exit, and steps are required",
                path.display()
            )
            .into());
        }

        let image = resolve_path(manifest_dir, fields[0])?;
        if !image.is_file() {
            return Err(format!(
                "{}:{line_number}: image not found: {}",
                path.display(),
                image.display()
            )
            .into());
        }
        if fields[1] != "RV64I" {
            return Err(format!(
                "{}:{line_number}: only RV64I is supported by this runner",
                path.display()
            )
            .into());
        }
        if fields[2] != "zeroed" {
            return Err(format!(
                "{}:{line_number}: initial_state must be 'zeroed'",
                path.display()
            )
            .into());
        }
        if fields[3] != "sentinel" {
            return Err(
                format!("{}:{line_number}: exit must be 'sentinel'", path.display()).into(),
            );
        }
        let steps = fields[5].parse::<usize>().map_err(|_| {
            format!(
                "{}:{line_number}: steps must be a positive integer",
                path.display()
            )
        })?;
        if steps == 0 {
            return Err(format!(
                "{}:{line_number}: steps must be greater than zero",
                path.display()
            )
            .into());
        }

        cases.push(RegressionCase {
            image: image.canonicalize()?,
            isa: fields[1].into(),
            initial_state: fields[2].into(),
            exit: fields[3].into(),
            tags: fields[4].into(),
            steps,
        });
    }

    if cases.is_empty() {
        return Err(format!("{} contains no regression cases", path.display()).into());
    }
    Ok(cases)
}

fn resolve_path(base: &Path, path: &str) -> Result<PathBuf, Box<dyn Error>> {
    let path = Path::new(path);
    let resolved = if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    };
    Ok(resolved)
}

fn run_tui(root: &Path, args: &[String]) -> Result<std::process::ExitStatus, std::io::Error> {
    Command::new("cargo")
        .arg("run")
        .arg("--quiet")
        .args(["-p", "gooney-tui", "--"])
        .args(args)
        .current_dir(root)
        .status()
}
