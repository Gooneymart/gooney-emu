use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "gooney")]
#[command(author = "Silicon IP Developer")]
#[command(version = "0.1.0")]
#[command(about = "Gooney-emu: Minimalist RV64I Simulator & Silicon IP Validator", long_about = None)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Interactive REPL shell for running RISC-V instructions
    Shell,

    /// Run a script, raw binary, or assembly file
    Run {
        #[arg(help = "Path to the binary or script file")]
        path: String,
    },

    /// Pre-flight check and compile a custom extension folder (e.g., custom-0)
    Lint {
        #[arg(
            help = "Target extension name (e.g., custom-0, custom-1)",
            default_value = "all"
        )]
        extension: String,
    },

    /// Run linter pre-flight check and securely connect a custom extension slot
    Connect {
        #[arg(help = "Target extension slot", default_value = "custom-0")]
        slot: String,
    },

    /// Disconnect all custom extensions and reset emulator core to vanilla state
    Reset,

    /// Trace comparison is not implemented in gooney-tui; use gooney-fpga when available
    Diff {
        #[arg(help = "Path to emulator retirement trace log")]
        emu_trace: String,
        #[arg(help = "Path to RTL simulation trace log")]
        rtl_trace: String,
    },

    /// Run gooney-core software-model tests (these do not test HDL)
    Test,

    /// Check a raw firmware image and verify the Gooney oracle reaches the co-sim exit store
    Preflight {
        /// Raw little-endian 32-bit instruction image
        #[arg(short, long)]
        binary: String,

        /// Maximum reference instructions to execute while looking for the exit store
        #[arg(long, default_value_t = 100_000)]
        max_instructions: usize,
    },

    /// Disassemble raw binary or ELF with custom opcode awareness
    Disasm {
        #[arg(help = "Path to target binary file")]
        path: String,
    },

    Analyze {
        /// Optional path to the HDL directory (defaults to 'hdl/')
        #[arg(short, long, default_value = "hdl")]
        path: String,
    },

    X86DecodeTest {
        #[arg(short, long, help = "Optional path to custom test vector file")]
        vector_file: Option<String>,
    },

    /// Compare HDL retirement records against Gooney's software execution model
    #[command(
        about = "Compare HDL retirement records against Gooney's software execution model",
        long_about = "Run one raw RV64 instruction image on the Verilated HDL core and the Gooney software reference model, then compare their retirement records through the test exit sentinel. This command performs co-simulation only; use the other top-level commands for separate analysis or test workflows."
    )]
    Cosim {
        /// Required raw little-endian 32-bit instruction image
        #[arg(short, long)]
        binary: String,

        /// Maximum number of RTL clock cycles before the run is incomplete
        #[arg(short, long, default_value_t = 1000)]
        steps: usize,

        /// Complete successfully after this many matching WB retirements instead of waiting for the exit sentinel
        #[arg(long)]
        retirements: Option<usize>,

        /// After a matched illegal event, clock this many no-flush cycles and verify younger work stays suppressed
        #[arg(
            long,
            default_value_t = 0,
            conflicts_with_all = ["fault_recovery_pc", "fault_flush_only"]
        )]
        fault_drain_cycles: usize,

        /// After a matched illegal event, assert flush for one cycle without redirect and check PC advances normally
        #[arg(long, default_value_t = false, conflicts_with = "fault_recovery_pc")]
        fault_flush_only: bool,

        /// After a matched illegal event, flush and redirect to this address, then resume lockstep there (decimal or 0x-prefixed)
        #[arg(long, value_parser = parse_u32, conflicts_with = "fault_flush_only")]
        fault_recovery_pc: Option<u32>,
    },

    /// Run cycle-driven control-flow and reset/reload checks against the HDL bridge
    CosimScenario {
        /// Raw little-endian 32-bit image containing arithmetic, memory, and custom-0 instructions
        #[arg(short, long)]
        binary: String,

        /// CSV cycle schedule: cycle,branch_taken,target_pc,stall,flush,expect_load_use
        #[arg(long)]
        schedule: String,
    },

    /// Run deterministic seeded random images through Gooney/RTL lockstep and write summary.json
    CosimRandom {
        /// First deterministic seed in the batch
        #[arg(long, default_value_t = 1)]
        seed: u64,

        /// Number of sequential seeds to run
        #[arg(long, default_value_t = 50)]
        count: usize,

        /// Instructions per generated image (60..=64, limited by bridge IMEM)
        #[arg(long = "len", default_value_t = 64)]
        length: usize,

        /// Inject one malformed CUSTOM_0 operation every N seeds; 0 disables fault injection
        #[arg(long, default_value_t = 0)]
        fault_every: usize,

        /// Maximum RTL cycles per seed
        #[arg(long, default_value_t = 2_000)]
        steps: usize,
    },

    /// HDL fuzzing is not implemented in gooney-tui; see the pre-synthesis checklist
    Fuzz {
        #[arg(
            short,
            long,
            default_value_t = 1000,
            help = "Number of random instruction cycles"
        )]
        count: usize,
    },
}

fn parse_u32(value: &str) -> Result<u32, String> {
    let (digits, radix) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
        .map_or((value, 10), |digits| (digits, 16));
    u32::from_str_radix(digits, radix)
        .map_err(|error| format!("invalid address {value:?}: {error}"))
}
