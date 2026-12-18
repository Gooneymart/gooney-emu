use crate::commands::firmware::{is_exit_store, read_raw_image, RESET_PC};
use gooneymart_emu::decoder::ExecutionResult;
use gooneymart_emu::vm::VirtualMachine;
use std::error::Error;

const REFERENCE_MEMORY_BYTES: usize = 16 * 1024 * 1024;

/// Check the raw firmware contract and confirm the software oracle can reach
/// the co-simulation exit store before starting the RTL.
pub fn execute(firmware_path: &str, instruction_budget: usize) -> Result<(), Box<dyn Error>> {
    if instruction_budget == 0 {
        return Err("instruction budget must be greater than zero".into());
    }

    let firmware = read_raw_image(firmware_path)?;
    let word_count = firmware.len() / 4;
    let last_pc = (RESET_PC as u64) + ((word_count - 1) * 4) as u64;

    let mut reference = VirtualMachine::new_without_plugins(REFERENCE_MEMORY_BYTES);
    reference
        .load_program(&firmware)
        .map_err(|error| format!("reference model could not load image: {error}"))?;

    println!("GOONEY RTL CO-SIMULATION IMAGE PREFLIGHT");
    println!("Image: {firmware_path}");
    println!("Format: raw little-endian 32-bit instructions");
    println!("Size: {} bytes ({word_count} words)", firmware.len());
    println!("Load range: 0x{RESET_PC:08X}..0x{last_pc:08X}");
    println!("Oracle instruction budget: {instruction_budget}");
    println!("RTL bridge/toolchain: not checked by this command\n");

    for executed in 0..instruction_budget {
        let pc = reference.cpu.pc;
        let instruction = reference
            .memory
            .read_u32(pc)
            .map_err(|error| format!("reference fetch failed at PC 0x{pc:016X}: {error}"))?;

        if is_exit_store(instruction, &reference.cpu) {
            println!(
                "PREFLIGHT PASS: Gooney reached the exit store at PC 0x{pc:016X} after {executed} instructions."
            );
            println!("This checks the image and software execution path only; it does not validate RTL behavior.");
            return Ok(());
        }

        match reference.step().map_err(|error| {
            format!("reference execution failed at PC 0x{pc:016X}, instruction 0x{instruction:08X}: {error}")
        })? {
            ExecutionResult::Ok => {}
            ExecutionResult::Halt => {
                return Err(format!(
                    "image halted with ECALL at PC 0x{pc:016X} before the required co-simulation exit store"
                )
                .into());
            }
            ExecutionResult::Trap(reason) => {
                return Err(format!(
                    "reference trapped after {executed} instructions at PC 0x{pc:016X}, instruction 0x{instruction:08X}: {reason}"
                )
                .into());
            }
        }
    }

    Err(format!(
        "INCOMPLETE: software reference did not reach the exit store within {instruction_budget} instructions; next PC=0x{:016X}",
        reference.cpu.pc
    )
    .into())
}
