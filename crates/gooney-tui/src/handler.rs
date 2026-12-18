use crate::cli::Commands;
use crate::commands;

pub fn handle_command(command: &Commands) {
    match command {
        Commands::Shell => commands::shell::execute(),
        Commands::Run { path } => commands::run::execute(path),
        Commands::Lint { extension } => commands::lint::execute(extension),
        Commands::Diff {
            emu_trace,
            rtl_trace,
        } => {
            if let Err(e) = commands::diff::execute(emu_trace, rtl_trace) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        Commands::Test => {
            if let Err(e) = commands::test_cmd::execute() {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        Commands::Reset => commands::reset::execute(),
        Commands::Disasm { path } => commands::disasm::execute(path),
        Commands::Analyze { path } => {
            if let Err(e) = crate::commands::analyze::execute(&path) {
                eprintln!("{}", e);
                std::process::exit(1);
            }
        }

        Commands::X86DecodeTest { vector_file } => {
            if let Err(e) = crate::commands::x86_decode_test::run(vector_file.clone()) {
                eprintln!("{}", e);
                std::process::exit(1);
            }
        }
        Commands::Cosim {
            binary,
            steps,
            retirements,
            fault_drain_cycles,
            fault_flush_only,
            fault_recovery_pc,
        } => {
            if let Err(e) = crate::commands::cosim::execute(
                binary,
                *steps,
                *retirements,
                *fault_drain_cycles,
                *fault_flush_only,
                *fault_recovery_pc,
            ) {
                eprintln!("{}", e);
                std::process::exit(1);
            }
        }
        Commands::CosimScenario { binary, schedule } => {
            if let Err(e) = crate::commands::cosim_scenario::execute(binary, schedule) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        Commands::CosimRandom {
            seed,
            count,
            length,
            fault_every,
            steps,
        } => {
            if let Err(e) =
                crate::commands::cosim_random::execute(*seed, *count, *length, *fault_every, *steps)
            {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        Commands::Preflight {
            binary,
            max_instructions,
        } => {
            if let Err(e) = commands::preflight::execute(binary, *max_instructions) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        Commands::Fuzz { count } => {
            if let Err(e) = commands::fuzz::execute(*count) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        Commands::Connect { slot } => {
            if let Err(e) = commands::connect::execute(slot) {
                eprintln!("❌ Failed to connect extension: {e}");
                std::process::exit(1);
            }
        }
    }
}
