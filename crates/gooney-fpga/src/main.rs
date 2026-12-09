use clap::{Parser, Subcommand};
mod checklist;
mod crv;
mod preflight;
mod regression;
mod reset_test;
mod trace;

#[derive(Parser)]
#[command(name = "gooney-fpga")]
#[command(
    about = "Pre-silicon DV and hardware validation utility for Gooney Emu",
    version = "0.1.0"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Run each firmware image through Gooney preflight and RTL/software co-simulation
    Regression {
        /// Directory containing raw .bin images (used when no manifest is given)
        #[arg(short, long, conflicts_with = "manifest")]
        dir: Option<String>,
        /// CSV case manifest: image,isa,initial_state,exit,tags,steps
        #[arg(short, long, conflicts_with = "dir")]
        manifest: Option<String>,
        /// RTL cycle limit for images discovered through --dir
        #[arg(long, default_value_t = 1000)]
        steps: usize,
    },
    /// Trace generation is not implemented; no trace will be written
    Trace {
        /// Path to the firmware binary
        #[arg(short, long)]
        firmware: String,
    },
    /// Reset testing is not implemented; no reset checks will be reported as passing
    ResetTest {
        /// Requested reset iterations (currently unsupported)
        #[arg(short, long, default_value_t = 100)]
        cycles: usize,
    },
    /// Check HDL tools, native bridge artifacts, and optionally a firmware image
    Preflight {
        /// Path to the HDL project containing the sim_bridge Makefile target
        #[arg(long, default_value = "../gooneymart_xzxt_hdl")]
        hdl_project: String,
        /// Build sim_bridge before checking the native archives
        #[arg(long)]
        build_bridge: bool,
        /// Optional raw image to validate with gooney-tui's software preflight
        #[arg(long)]
        binary: Option<String>,
    },
    Checklist,
    /// Constrained-random HDL execution is not implemented
    Crv,
}

fn main() {
    let cli = Cli::parse();

    match &cli.command {
        Commands::Regression {
            dir,
            manifest,
            steps,
        } => {
            if let Err(e) = regression::run_regression(dir.as_deref(), manifest.as_deref(), *steps)
            {
                eprintln!("[Error] Regression suite failed to execute: {}", e);
                std::process::exit(1);
            }
        }
        Commands::Trace { firmware } => {
            if let Err(e) = trace::generate_trace(firmware, None) {
                eprintln!("[Error] Failed to generate trace: {}", e);
                std::process::exit(1);
            }
        }
        Commands::ResetTest { cycles } => {
            if let Err(e) = reset_test::run_reset_test(*cycles) {
                eprintln!("[Error] Reset test failed: {}", e);
                std::process::exit(1);
            }
        }
        Commands::Preflight {
            hdl_project,
            build_bridge,
            binary,
        } => {
            if let Err(e) = preflight::run(hdl_project, *build_bridge, binary.as_deref()) {
                eprintln!("[Error] Preflight failed: {}", e);
                std::process::exit(1);
            }
        }
        Commands::Checklist => {
            if let Err(e) = checklist::print_checklist() {
                eprintln!("[Error] Failed to print checklist: {}", e);
                std::process::exit(1);
            }
        }

        Commands::Crv => {
            if let Err(e) = crv::run_cocotb_crv() {
                eprintln!("[Error] CRV execution failed: {}", e);
                std::process::exit(1);
            }
        }
    }
}
