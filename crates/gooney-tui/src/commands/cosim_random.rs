use crate::commands::cosim::{self, LockstepObservations};
use crate::commands::firmware::RESET_PC;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const MIN_IMAGE_LEN: usize = 61;
const DATA_REGION_OFFSET: i32 = 0x1000;
const FLAG_OP_NAMES: [&str; 14] = [
    "ADD", "ADC", "SUB", "SBB", "AND", "OR", "XOR", "INC", "DEC", "SHL", "SHR", "SAR", "ROL", "ROR",
];

#[derive(Clone, Debug, PartialEq, Eq)]
struct GeneratedImage {
    words: Vec<u32>,
    fault_index: usize,
}

#[derive(Default)]
struct Coverage {
    rv64i_alu: u64,
    rv64i_load: u64,
    rv64i_store: u64,
    updflag: [u64; 14],
    evalcond: [u64; 16],
    subreg: [[u64; 8]; 4],
    gpr_forward_ex_ex: u64,
    gpr_forward_mem_ex: u64,
    gpr_forward_wb_ex: u64,
    fwd_cin: u64,
    fwd_cf: u64,
    updflag_to_evalcond: u64,
    load_use_opportunities: u64,
    load_use_stalls_observed: u64,
    rd_x0_suppression: u64,
    fault_containment: u64,
}

#[derive(Clone)]
struct SeedResult {
    seed: u64,
    passed: bool,
    error: Option<String>,
}

struct FirstFailure {
    seed: u64,
    image: String,
    artifact_dir: Option<String>,
    error: String,
}

pub fn execute(
    seed: u64,
    count: usize,
    length: usize,
    fault_every: usize,
    cycle_budget: usize,
) -> Result<(), Box<dyn Error>> {
    if count == 0 {
        return Err("--count must be greater than zero".into());
    }
    if length < MIN_IMAGE_LEN || length > 64 {
        return Err(format!("--len must be between {MIN_IMAGE_LEN} and 64 (IMEM capacity)").into());
    }
    if cycle_budget == 0 {
        return Err("--steps must be greater than zero".into());
    }
    let last_seed = seed
        .checked_add(count as u64 - 1)
        .ok_or("--seed + --count overflows u64")?;

    let artifact_root = artifact_root();
    fs::create_dir_all(&artifact_root)?;
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let commit = command_output("git", &["-C", path_arg(&repo_root)?, "rev-parse", "HEAD"])?;
    let rustc_version = command_output("rustc", &["--version"])?;
    let bridge_path = bridge_path()?;
    let bridge_sha256 = sha256(&bridge_path)?;

    println!(
        "SEEDED GOONEY RTL / SOFTWARE LOCKSTEP: seeds {seed}..={last_seed}, {} instructions per image",
        length
    );
    println!("Bridge: {} ({bridge_sha256})", bridge_path.display());

    let mut coverage = Coverage::default();
    let mut results = Vec::new();
    let mut first_failure = None;
    for offset in 0..count {
        let current_seed = seed + offset as u64;
        let inject_fault = fault_every != 0 && (offset + 1) % fault_every == 0;
        let mut generated = generate_image(current_seed, length);
        if inject_fault {
            generated.words[generated.fault_index] = custom0(0, 0, 1, 0, 14, 0);
        }

        coverage.record_program(&generated.words);
        let firmware = words_to_bytes(&generated.words);
        let recovery_pc = inject_fault.then_some(RESET_PC + (generated.fault_index as u32 + 1) * 4);
        let expected_retirements = length - usize::from(inject_fault);
        let mut observations = LockstepObservations::default();
        let run = cosim::run_generated_image(
            &firmware,
            cycle_budget,
            expected_retirements,
            recovery_pc,
            &artifact_root,
            &mut observations,
        );
        coverage.record_run(observations, inject_fault);

        match run {
            Ok(()) => {
                results.push(SeedResult {
                    seed: current_seed,
                    passed: true,
                    error: None,
                });
                println!(
                    "[PASS] seed={current_seed} retirements={} fetch_pc_holds={} fault_injected={inject_fault}",
                    observations.retirements, observations.fetch_pc_hold_cycles
                );
            }
            Err(error) => {
                let error = error.to_string();
                let artifact_dir = diagnostics_path(&error);
                results.push(SeedResult {
                    seed: current_seed,
                    passed: false,
                    error: Some(error.clone()),
                });
                first_failure = Some(FirstFailure {
                    seed: current_seed,
                    image: "failing.bin".into(),
                    artifact_dir,
                    error,
                });
                println!("[FAIL] seed={current_seed}; stopping at first mismatch");
                break;
            }
        }
    }

    let passed = results.iter().filter(|result| result.passed).count();
    let failed = results.len() - passed;
    let summary = render_summary(
        &commit,
        &rustc_version,
        &bridge_path,
        &bridge_sha256,
        seed,
        last_seed,
        count,
        length,
        fault_every,
        cycle_budget,
        &artifact_root,
        &coverage,
        &results,
        first_failure.as_ref(),
    );
    let summary_path = artifact_root.join("summary.json");
    fs::write(&summary_path, summary)?;
    println!(
        "Summary: {passed} passed, {failed} failed; JSON: {}",
        summary_path.display()
    );

    if let Some(failure) = first_failure {
        return Err(format!(
            "seeded lockstep stopped at first failure (seed {}): {}",
            failure.seed, failure.error
        )
        .into());
    }
    Ok(())
}

fn generate_image(seed: u64, length: usize) -> GeneratedImage {
    let mut random = SplitMix64::new(seed);
    let mut words = vec![
        addi(1, 0, 0x7f),
        addi(2, 0, 1),
        add(3, 1, 2),
        op(4, 3, 1, 0b000, true),
        addi(0, 4, 1),
        addi(20, 0, 0x80),
        slli(20, 20, 24),
        slli(2, 2, DATA_REGION_OFFSET.trailing_zeros() as u8),
        add(20, 20, 2),
        addi(21, 0, random.range(1, 127) as i32),
    ];

    let byte_offset = random.range(0, 7) as i32;
    words.extend([
        store(21, 20, byte_offset, 0),
        load(22, 20, byte_offset, 0b100),
        add(23, 22, 21),
        store(21, 20, 4, 1),
        load(24, 20, 4, 0b101),
        store(21, 20, 0, 2),
        load(25, 20, 0, 0b110),
    ]);

    words.extend([
        addi(1, 0, random.range(1, 20) as i32),
        add(2, 1, 1),
        addi(3, 0, random.range(1, 20) as i32),
        addi(4, 0, random.range(1, 20) as i32),
        add(5, 3, 4),
        addi(6, 0, random.range(1, 20) as i32),
        addi(7, 0, random.range(1, 20) as i32),
        addi(8, 0, random.range(1, 20) as i32),
        add(9, 6, 7),
    ]);

    for operation in 0..14 {
        let width = random.range(0, 3) as u8;
        let rhs = if matches!(operation, 7 | 8) { 0 } else { 2 };
        words.push(custom0(0, 0, 1, rhs, operation, width));
    }
    for condition in 0..16 {
        words.push(custom0(1, 1 + condition, 0, 0, condition, 0));
    }

    words.extend([addi(18, 0, 0x65), addi(18, 18, 3)]);
    let available_pairs = length.saturating_sub(words.len() + 2);
    let mut legal_pairs = (0..4)
        .flat_map(|width| (0..(8 >> width)).map(move |lane| (width, lane)))
        .collect::<Vec<_>>();
    if available_pairs != 0 {
        let group_count = legal_pairs.len().div_ceil(available_pairs);
        let start = (seed as usize % group_count) * available_pairs;
        legal_pairs.rotate_left(start);
    }
    for (index, (width, lane)) in legal_pairs.into_iter().take(available_pairs).enumerate() {
        words.push(custom0(2, 10 + index as u8, 18, lane, 0, width));
    }

    let fault_index = words.len();
    while words.len() < length {
        words.push(random_instruction(&mut random));
    }
    GeneratedImage { words, fault_index }
}

fn random_instruction(random: &mut SplitMix64) -> u32 {
    let destination = random.range(1, 17) as u8;
    let source_a = random.range(1, 17) as u8;
    let source_b = random.range(1, 17) as u8;
    match random.range(0, 8) {
        0 => addi(destination, source_a, random.range(-64, 63) as i32),
        1 => {
            let (funct3, subtract) = match random.range(0, 9) {
                0 => (0b000, false),
                1 => (0b000, true),
                2 => (0b001, false),
                3 => (0b010, false),
                4 => (0b011, false),
                5 => (0b100, false),
                6 => (0b101, false),
                7 => (0b101, true),
                8 => (0b110, false),
                _ => (0b111, false),
            };
            op(destination, source_a, source_b, funct3, subtract)
        }
        2 => match random.range(0, 6) {
            0 => i_type(destination, source_a, random.range(-64, 63) as i32, 0b010),
            1 => i_type(destination, source_a, random.range(-64, 63) as i32, 0b011),
            2 => i_type(destination, source_a, random.range(0, 63) as i32, 0b100),
            3 => i_type(destination, source_a, random.range(0, 63) as i32, 0b110),
            4 => i_type(destination, source_a, random.range(0, 63) as i32, 0b111),
            _ => slli(destination, source_a, random.range(0, 63) as u8),
        },
        3 => {
            let operation = random.range(0, 13) as u8;
            let rhs = if matches!(operation, 7 | 8) {
                0
            } else {
                source_b
            };
            custom0(0, 0, source_a, rhs, operation, random.range(0, 3) as u8)
        }
        4 => custom0(1, destination, 0, 0, random.range(0, 15) as u8, 0),
        5 => {
            let width = random.range(0, 3) as u8;
            let lane = random.range(0, 7 >> width) as u8;
            custom0(2, destination, 18, lane, 0, width)
        }
        6 => {
            let (width, funct3) = match random.range(0, 3) {
                0 => (1, 0),
                1 => (2, 1),
                _ => (4, 2),
            };
            // Generated HDL tests keep each access within one 64-bit beat.
            let offset = random.range(0, 8 / width - 1) as i32 * width as i32;
            store(source_b, 20, offset, funct3)
        }
        7 => {
            let (width, funct3) = match random.range(0, 5) {
                0 => (1, 0),
                1 => (1, 4),
                2 => (2, 1),
                3 => (2, 5),
                _ => (4, 2),
            };
            // Gooney supports cross-beat accesses; these randomized HDL cases do not.
            let offset = random.range(0, 8 / width - 1) as i32 * width as i32;
            load(destination, 20, offset, funct3)
        }
        _ => add(0, source_a, source_b),
    }
}

fn addi(rd: u8, rs1: u8, immediate: i32) -> u32 {
    encode_i(rd, rs1, immediate, 0, 0x13)
}

fn i_type(rd: u8, rs1: u8, immediate: i32, funct3: u8) -> u32 {
    encode_i(rd, rs1, immediate, funct3, 0x13)
}

fn encode_i(rd: u8, rs1: u8, immediate: i32, funct3: u8, opcode: u8) -> u32 {
    (((immediate as u32) & 0xfff) << 20)
        | ((rs1 as u32) << 15)
        | ((funct3 as u32) << 12)
        | ((rd as u32) << 7)
        | opcode as u32
}

fn load(rd: u8, rs1: u8, immediate: i32, funct3: u8) -> u32 {
    encode_i(rd, rs1, immediate, funct3, 0x03)
}

fn store(rs2: u8, rs1: u8, immediate: i32, funct3: u8) -> u32 {
    let imm = immediate as u32 & 0xfff;
    ((imm >> 5) << 25)
        | ((rs2 as u32) << 20)
        | ((rs1 as u32) << 15)
        | ((funct3 as u32) << 12)
        | ((imm & 0x1f) << 7)
        | 0x23
}

fn slli(rd: u8, rs1: u8, shift: u8) -> u32 {
    (((shift as u32) & 0x3f) << 20)
        | ((rs1 as u32) << 15)
        | (0b001 << 12)
        | ((rd as u32) << 7)
        | 0x13
}

fn add(rd: u8, rs1: u8, rs2: u8) -> u32 {
    op(rd, rs1, rs2, 0, false)
}

fn op(rd: u8, rs1: u8, rs2: u8, funct3: u8, subtract: bool) -> u32 {
    ((if subtract { 0x20u32 } else { 0 }) << 25)
        | ((rs2 as u32) << 20)
        | ((rs1 as u32) << 15)
        | ((funct3 as u32) << 12)
        | ((rd as u32) << 7)
        | 0x33
}

fn custom0(funct3: u8, rd: u8, rs1: u8, rs2: u8, subop: u8, width: u8) -> u32 {
    ((((subop as u32) << 2) | (width as u32)) << 25)
        | ((rs2 as u32) << 20)
        | ((rs1 as u32) << 15)
        | ((funct3 as u32) << 12)
        | ((rd as u32) << 7)
        | 0x0b
}

fn words_to_bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

#[derive(Clone, Copy)]
struct SplitMix64(u64);

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ (value >> 31)
    }

    fn range(&mut self, min: i64, max: i64) -> i64 {
        min + (self.next() % (max - min + 1) as u64) as i64
    }
}

impl Coverage {
    fn record_program(&mut self, words: &[u32]) {
        let mut last_writer = [None; 32];
        let mut last_flag_writer = None;
        for (index, &instruction) in words.iter().enumerate() {
            let opcode = instruction & 0x7f;
            let funct3 = ((instruction >> 12) & 7) as u8;
            let rd = ((instruction >> 7) & 0x1f) as usize;
            if matches!(opcode, 0x03 | 0x13 | 0x17 | 0x1b | 0x33 | 0x37 | 0x3b) {
                self.rv64i_alu += 1;
            }
            if opcode == 0x03 {
                self.rv64i_load += 1;
                let destination = ((instruction >> 7) & 0x1f) as usize;
                if destination != 0
                    && words
                        .get(index + 1)
                        .is_some_and(|next| source_registers(*next).contains(&destination))
                {
                    self.load_use_opportunities += 1;
                }
            } else if opcode == 0x23 {
                self.rv64i_store += 1;
            }

            if opcode == 0x0b {
                let funct7 = (instruction >> 25) & 0x7f;
                let subop = (funct7 >> 2) as usize;
                let width = (funct7 & 3) as usize;
                match funct3 {
                    0 if subop < self.updflag.len() => {
                        self.updflag[subop] += 1;
                        let recent_flag_writer =
                            last_flag_writer.is_some_and(|previous| index - previous <= 3);
                        if matches!(subop, 1 | 3) && recent_flag_writer {
                            self.fwd_cin += 1;
                        }
                        if matches!(subop, 7 | 8) && recent_flag_writer {
                            self.fwd_cf += 1;
                        }
                        last_flag_writer = Some(index);
                    }
                    1 if subop < self.evalcond.len() => {
                        self.evalcond[subop] += 1;
                        if last_flag_writer.is_some_and(|previous| index - previous <= 3) {
                            self.updflag_to_evalcond += 1;
                        }
                    }
                    2 if width < 4 => {
                        let lane = ((instruction >> 20) & 7) as usize;
                        if lane < (8 >> width) {
                            self.subreg[width][lane] += 1;
                        }
                    }
                    _ => {}
                }
            }
            if writes_rd(instruction) && rd == 0 {
                self.rd_x0_suppression += 1;
            }

            for source in source_registers(instruction) {
                if source == 0 {
                    continue;
                }
                if let Some(previous) = last_writer[source] {
                    match index - previous {
                        1 => self.gpr_forward_ex_ex += 1,
                        2 => self.gpr_forward_mem_ex += 1,
                        3 => self.gpr_forward_wb_ex += 1,
                        _ => {}
                    }
                }
            }
            if writes_rd(instruction) && rd != 0 {
                last_writer[rd] = Some(index);
            }
        }
    }

    fn record_run(&mut self, run: LockstepObservations, fault_injected: bool) {
        self.load_use_stalls_observed += run.fetch_pc_hold_cycles as u64;
        if fault_injected && run.illegal_events != 0 {
            self.fault_containment += 1;
        }
    }

    fn render_json(&self) -> String {
        let updflag = FLAG_OP_NAMES
            .iter()
            .enumerate()
            .map(|(index, name)| format!("{}:{}", json_string(name), self.updflag[index]))
            .collect::<Vec<_>>()
            .join(",");
        let evalcond = self
            .evalcond
            .iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let subreg = (0..4)
            .flat_map(|width| {
                (0..(8 >> width)).map(move |lane| {
                    format!(
                        "{{\"width_bits\":{},\"lane\":{},\"hits\":{}}}",
                        8 << width,
                        lane,
                        self.subreg[width][lane]
                    )
                })
            })
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"rv64i_alu\":{},\"rv64i_load\":{},\"rv64i_store\":{},\"updflag_ops\":{{{updflag}}},\"evalcond_ids\":[{evalcond}],\"subreg_width_lane\":[{subreg}],\"forwarding_opportunities\":{{\"ex_to_ex\":{},\"mem_to_ex\":{},\"wb_to_ex\":{},\"fwd_cin\":{},\"fwd_cf\":{},\"updflag_to_evalcond\":{},\"load_use_opportunities\":{},\"load_use_stalls_observed\":{},\"rd_x0_suppression\":{},\"fault_containment\":{}}}}}",
            self.rv64i_alu,
            self.rv64i_load,
            self.rv64i_store,
            self.gpr_forward_ex_ex,
            self.gpr_forward_mem_ex,
            self.gpr_forward_wb_ex,
            self.fwd_cin,
            self.fwd_cf,
            self.updflag_to_evalcond,
            self.load_use_opportunities,
            self.load_use_stalls_observed,
            self.rd_x0_suppression,
            self.fault_containment,
        )
    }
}

fn source_registers(instruction: u32) -> Vec<usize> {
    let opcode = instruction & 0x7f;
    let rs1 = ((instruction >> 15) & 0x1f) as usize;
    let rs2 = ((instruction >> 20) & 0x1f) as usize;
    match opcode {
        0x13 | 0x03 => vec![rs1],
        0x33 | 0x23 => vec![rs1, rs2],
        0x0b => match (instruction >> 12) & 7 {
            0 => {
                let subop = (instruction >> 27) & 0x1f;
                if matches!(subop, 7 | 8) {
                    vec![rs1]
                } else {
                    vec![rs1, rs2]
                }
            }
            2 => vec![rs1],
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

fn writes_rd(instruction: u32) -> bool {
    let opcode = instruction & 0x7f;
    match opcode {
        0x03 | 0x13 | 0x17 | 0x1b | 0x33 | 0x37 | 0x3b => true,
        0x0b => matches!((instruction >> 12) & 7, 1 | 2),
        _ => false,
    }
}

fn artifact_root() -> PathBuf {
    std::env::var_os("GOONEY_COSIM_ARTIFACT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("cosim-artifacts"))
}

fn bridge_path() -> Result<PathBuf, Box<dyn Error>> {
    let directory = std::env::var_os("GOONEY_SIM_LIB_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sim/obj_dir"));
    let path = directory.join("libgooney_sim.so");
    Ok(path.canonicalize()?)
}

fn sha256(path: &Path) -> Result<String, Box<dyn Error>> {
    let output = Command::new("sha256sum").arg(path).output()?;
    if !output.status.success() {
        return Err(format!("sha256sum failed for {}: {}", path.display(), output.status).into());
    }
    let stdout = String::from_utf8(output.stdout)?;
    stdout
        .split_whitespace()
        .next()
        .map(str::to_owned)
        .ok_or_else(|| format!("sha256sum returned no digest for {}", path.display()).into())
}

fn command_output(command: &str, args: &[&str]) -> Result<String, Box<dyn Error>> {
    let output = Command::new(command).args(args).output()?;
    if !output.status.success() {
        return Err(format!("{command} {} failed: {}", args.join(" "), output.status).into());
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn path_arg(path: &Path) -> Result<&str, Box<dyn Error>> {
    path.to_str()
        .ok_or_else(|| format!("path is not valid UTF-8: {}", path.display()).into())
}

fn diagnostics_path(error: &str) -> Option<String> {
    error
        .lines()
        .find_map(|line| line.strip_prefix("Cosimulation diagnostics saved to "))
        .map(str::to_owned)
}

fn render_summary(
    commit: &str,
    rustc_version: &str,
    bridge_path: &Path,
    bridge_sha256: &str,
    first_seed: u64,
    last_seed: u64,
    requested_count: usize,
    length: usize,
    fault_every: usize,
    cycle_budget: usize,
    artifact_root: &Path,
    coverage: &Coverage,
    results: &[SeedResult],
    first_failure: Option<&FirstFailure>,
) -> String {
    let argv = std::env::args()
        .map(|argument| json_string(&argument))
        .collect::<Vec<_>>()
        .join(",");
    let env = [
        "GOONEY_SIM_LIB_DIR",
        "GOONEY_COSIM_ARTIFACT_DIR",
        "GOONEY_COSIM_SEED",
        "GOONEY_COSIM_SEEDS",
    ]
    .iter()
    .map(|key| {
        let value = std::env::var(key).ok();
        format!(
            "{}:{}",
            json_string(key),
            value.map_or_else(|| "null".into(), |value| json_string(&value))
        )
    })
    .collect::<Vec<_>>()
    .join(",");
    let runs = results
        .iter()
        .map(|result| {
            let error = result
                .error
                .as_deref()
                .map_or_else(|| "null".into(), json_string);
            format!(
                "{{\"seed\":{},\"status\":{},\"error\":{error}}}",
                result.seed,
                json_string(if result.passed { "pass" } else { "fail" })
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let failure = first_failure.map_or_else(
        || "null".into(),
        |failure| {
            format!(
                "{{\"seed\":{},\"image\":{},\"artifact_dir\":{},\"error\":{}}}",
                failure.seed,
                json_string(&failure.image),
                failure
                    .artifact_dir
                    .as_deref()
                    .map_or_else(|| "null".into(), json_string),
                json_string(&failure.error),
            )
        },
    );
    let passed = results.iter().filter(|result| result.passed).count();
    format!(
        "{{\n  \"schema_version\":1,\n  \"gooney_emu_commit\":{},\n  \"rustc_version\":{},\n  \"bridge\":{{\"path\":{},\"sha256\":{}}},\n  \"artifact_dir\":{},\n  \"command\":{{\"argv\":[{argv}],\"parameters\":{{\"seed\":{first_seed},\"count\":{requested_count},\"length\":{length},\"fault_every\":{fault_every},\"cycle_budget\":{cycle_budget}}},\"environment\":{{{env}}}}},\n  \"seed_range\":{{\"first\":{first_seed},\"last\":{last_seed},\"requested_count\":{requested_count},\"executed_count\":{}}},\n  \"results\":{{\"passed\":{passed},\"failed\":{},\"not_run\":{},\"runs\":[{runs}]}},\n  \"coverage_method\":\"Instruction categories and forwarding paths are counted from generated dependency structure; load-use stalls are observed as fetch-PC hold cycles with no external stall/redirect input. Internal forwarding select wires are not exposed by the bridge.\",\n  \"coverage\":{},\n  \"first_failure\":{}\n}}\n",
        json_string(commit),
        json_string(rustc_version),
        json_string(&bridge_path.display().to_string()),
        json_string(bridge_sha256),
        json_string(&artifact_root.display().to_string()),
        results.len(),
        results.len() - passed,
        requested_count - results.len(),
        coverage.render_json(),
        failure,
    )
}

fn json_string(value: &str) -> String {
    let mut output = String::from("\"");
    for character in value.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            character if character.is_control() => {
                output.push_str(&format!("\\u{:04x}", character as u32))
            }
            character => output.push(character),
        }
    }
    output.push('"');
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use gooneymart_emu::decoder::ExecutionResult;
    use gooneymart_emu::vm::VirtualMachine;

    #[test]
    fn generated_images_are_reproducible_and_cover_custom0() {
        let first = generate_image(100, 64);
        assert_eq!(first, generate_image(100, 64));
        assert_ne!(first.words, generate_image(101, 64).words);

        let mut coverage = Coverage::default();
        for seed in 100..104 {
            let generated = generate_image(seed, 64);
            assert_eq!(generated.words.len(), 64);
            coverage.record_program(&generated.words);
            let mut reference = VirtualMachine::new_without_plugins(16 * 1024 * 1024);
            reference
                .load_program(&words_to_bytes(&generated.words))
                .unwrap();
            for _ in 0..10 {
                assert_eq!(reference.step().unwrap(), ExecutionResult::Ok);
            }
            assert_eq!(
                reference.cpu.read_reg(20),
                RESET_PC as u64 + DATA_REGION_OFFSET as u64
            );
            assert_eq!(
                reference
                    .memory
                    .read_u64(RESET_PC as u64 + DATA_REGION_OFFSET as u64)
                    .unwrap(),
                0
            );
            for _ in 10..generated.words.len() {
                assert_eq!(reference.step().unwrap(), ExecutionResult::Ok);
            }
        }

        assert!(coverage.updflag.iter().all(|hits| *hits >= 3));
        assert!(coverage.evalcond.iter().all(|hits| *hits >= 3));
        for width in 0..4 {
            for lane in 0..(8 >> width) {
                assert!(
                    coverage.subreg[width][lane] > 0,
                    "missing SUBREG {width}/{lane}"
                );
            }
        }
        assert!(coverage.rd_x0_suppression > 0);
    }

    #[test]
    fn json_string_escapes_control_characters() {
        assert_eq!(json_string("seed=\"x\"\n"), "\"seed=\\\"x\\\"\\n\"");
    }

    #[test]
    fn summary_counts_seeds_skipped_after_first_failure() {
        let results = [SeedResult {
            seed: 1,
            passed: false,
            error: Some("mismatch".into()),
        }];
        let failure = FirstFailure {
            seed: 1,
            image: "failing.bin".into(),
            artifact_dir: Some("/tmp/cosim".into()),
            error: "mismatch".into(),
        };
        let summary = render_summary(
            "commit",
            "rustc",
            Path::new("/tmp/libgooney_sim.so"),
            "sha256",
            1,
            5,
            5,
            64,
            0,
            2000,
            Path::new("/tmp/artifacts"),
            &Coverage::default(),
            &results,
            Some(&failure),
        );

        assert!(summary.contains("\"executed_count\":1"));
        assert!(summary.contains("\"passed\":0,\"failed\":1,\"not_run\":4"));
        assert!(summary.contains("\"seed\":1"));
    }
}
