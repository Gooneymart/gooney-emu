use gooneymart_emu::cpu::CpuState;
use std::fs;
use std::io;
use std::path::Path;

pub const RESET_PC: u32 = 0x8000_0000;
pub const EXIT_ADDR: u64 = 0xFFFF_FF80;

/// Read and validate a raw little-endian image of 32-bit instructions for the
/// current HDL bridge contract.
pub fn read_raw_image(path: &str) -> Result<Vec<u8>, io::Error> {
    if !Path::new(path).is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("firmware binary not found at '{path}'"),
        ));
    }

    let firmware = fs::read(path)?;
    if firmware.is_empty() || firmware.len() % 4 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "firmware must contain a non-empty sequence of 32-bit instructions; got {} bytes",
                firmware.len()
            ),
        ));
    }

    let last_addr = (RESET_PC as u64) + firmware.len() as u64 - 4;
    if last_addr > u32::MAX as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "firmware does not fit in the HDL's 32-bit instruction address space",
        ));
    }

    Ok(firmware)
}

/// Return true when this instruction stores to the co-simulation completion
/// address using the current reference register state.
pub fn is_exit_store(instruction: u32, cpu: &CpuState) -> bool {
    if instruction & 0x7f != 0x23 {
        return false;
    }

    let rs1 = ((instruction >> 15) & 0x1f) as usize;
    let imm12 = (((instruction >> 25) & 0x7f) << 5) | ((instruction >> 7) & 0x1f);
    let imm = ((imm12 as i32) << 20 >> 20) as i64;
    cpu.read_reg(rs1).wrapping_add(imm as u64) == EXIT_ADDR
}
