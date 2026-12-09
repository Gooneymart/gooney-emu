use crate::cpu::CpuState;
use crate::decoder::ExecutionResult;

/// Execute the implemented unprivileged system instructions. This crate does
/// not model privileged trap entry or a CSR file; Decoder applies the runner's
/// ECALL-as-halt convention before dispatching here.
pub fn execute(opcode: u32, instruction: u32, cpu: &mut CpuState) -> ExecutionResult {
    match opcode {
        0x0F => {
            let funct3 = (instruction >> 12) & 0x7;
            let rd = (instruction >> 7) & 0x1F;
            let rs1 = (instruction >> 15) & 0x1F;
            match funct3 {
                0x0 if rd == 0 && rs1 == 0 => {
                    // FENCE is a no-op in this single-hart, sequential memory
                    // model; there are no other observers to order against.
                    cpu.pc = cpu.pc.wrapping_add(4);
                    ExecutionResult::Ok
                }
                0x1 if instruction >> 20 == 0 && rd == 0 && rs1 == 0 => {
                    // The model fetches from memory on every step and has no
                    // instruction cache, so FENCE.I requires no extra action.
                    cpu.pc = cpu.pc.wrapping_add(4);
                    ExecutionResult::Ok
                }
                _ => ExecutionResult::Trap(format!(
                    "Illegal MISC-MEM instruction encoding: 0x{instruction:08X}"
                )),
            }
        }
        0x73 => match instruction {
            0x0000_0073 => ExecutionResult::Trap("ECALL executed".to_string()),
            0x0010_0073 => ExecutionResult::Trap("EBREAK executed".to_string()),
            _ => ExecutionResult::Trap(format!(
                "SYSTEM/CSR instruction is not implemented by this RV64I execution environment: 0x{instruction:08X}"
            )),
        },
        _ => ExecutionResult::Trap(format!("Unknown system opcode: 0x{opcode:X}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu::CpuState;
    use crate::decoder::ExecutionResult;

    #[test]
    fn test_fence() {
        let mut cpu = CpuState::new();
        let initial_pc = cpu.pc;
        let fence_instr = 0x0000000F;
        let res = execute(0x0F, fence_instr, &mut cpu);

        assert_eq!(res, ExecutionResult::Ok);
        assert_eq!(cpu.pc, initial_pc + 4);
    }

    #[test]
    fn test_ecall() {
        let mut cpu = CpuState::new();
        let ecall_instr = 0x00000073;
        let res = execute(0x73, ecall_instr, &mut cpu);

        assert_eq!(res, ExecutionResult::Trap("ECALL executed".to_string()));
    }
}
