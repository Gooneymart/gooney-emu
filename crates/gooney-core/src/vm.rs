use crate::cpu::{CpuState, CustomHandler};
use crate::decoder::{Decoder, ExecutionResult};
use crate::memory::Memory;
use std::path::Path;

pub struct VirtualMachine {
    pub cpu: CpuState,
    pub memory: Memory,
    _library_handles: Vec<libloading::Library>,
}

impl VirtualMachine {
    pub fn new(mem_size: usize) -> Self {
        Self::with_plugins(mem_size, true)
    }

    /// Create a reference VM without loading interactive extension plugins.
    /// Co-simulation uses this so the architectural oracle is deterministic.
    pub fn new_without_plugins(mem_size: usize) -> Self {
        Self::with_plugins(mem_size, false)
    }

    fn with_plugins(mem_size: usize, load_plugins: bool) -> Self {
        let mut cpu = CpuState::new();
        let mut library_handles = Vec::new();

        // Automatically scan plugin slots (0 to 3) for connected extensions and compiled artifacts
        let slots = if load_plugins { 0..4 } else { 0..0 };
        for slot in slots {
            let marker_path = format!("extensions/custom-{}/.connected", slot);
            if Path::new(&marker_path).exists() {
                let lib_path = format!("crates/gooney-core/plugins/slot_{}.so", slot);
                if Path::new(&lib_path).exists() {
                    unsafe {
                        match libloading::Library::new(&lib_path) {
                            Ok(lib) => {
                                match lib.get::<libloading::Symbol<CustomHandler>>(b"execute") {
                                    Ok(func) => {
                                        let raw_fn: CustomHandler = **func;
                                        cpu.custom_handlers[slot] = Some(raw_fn);
                                        library_handles.push(lib);
                                        println!("🔌 [Core] Dynamically loaded plugin for slot custom-{} from {}", slot, lib_path);
                                    }
                                    Err(e) => println!(
                                        "⚠️ Failed to find 'execute' symbol in {}: {}",
                                        lib_path, e
                                    ),
                                }
                            }
                            Err(e) => println!("⚠️ Failed to load library {}: {}", lib_path, e),
                        }
                    }
                }
            }
        }

        Self {
            cpu,
            memory: Memory::new(mem_size, 0x80000000),
            _library_handles: library_handles,
        }
    }

    /// Load a raw binary into memory at the default start address (0x80000000)
    pub fn load_program(&mut self, bin: &[u8]) -> Result<(), &'static str> {
        self.memory.load_binary(0x80000000, bin)
    }

    /// Execute a single instruction cycle
    pub fn step(&mut self) -> Result<ExecutionResult, &'static str> {
        let pc = self.cpu.pc;

        // This core implements RV64I without the C extension (IALIGN=32).
        if pc & 0x3 != 0 {
            return Ok(ExecutionResult::Trap(format!(
                "Instruction-address-misaligned PC: 0x{pc:016X}"
            )));
        }

        // 1. Fetch 32-bit instruction from memory
        let instruction = self.memory.read_u32(pc)?;

        // 2. Decode and Execute
        let result = Decoder::decode_and_execute(instruction, &mut self.cpu, &mut self.memory);

        Ok(result)
    }

    /// Run until the environment's ECALL halt convention, a trap, or timeout.
    /// Traps and timeouts are errors so callers cannot mistake them for passes.
    pub fn run(&mut self, max_steps: usize) -> Result<(), String> {
        for _ in 0..max_steps {
            let outcome = self.step().map_err(|reason| {
                format!(
                    "Instruction fetch failed at PC 0x{:016X}: {reason}",
                    self.cpu.pc
                )
            })?;
            match outcome {
                ExecutionResult::Ok => {}
                ExecutionResult::Trap(reason) => {
                    return Err(format!(
                        "Execution trapped at PC 0x{:016X}: {reason}",
                        self.cpu.pc
                    ));
                }
                ExecutionResult::Halt => {
                    return Ok(());
                }
            }
        }
        Err(format!(
            "Reached max instruction limit ({max_steps}) without halting"
        ))
    }
}
