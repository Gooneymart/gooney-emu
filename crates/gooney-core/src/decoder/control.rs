use super::sign_extend;
use super::ExecutionResult;
use crate::cpu::CpuState;

pub fn execute(
    opcode: u32,
    instruction: u32,
    rd: usize,
    rs1: usize,
    rs2: usize,
    funct3: u32,
    cpu: &mut CpuState,
) -> ExecutionResult {
    match opcode {
        // JAL (Jump and Link) - Opcode 0x6F
        0x6F => {
            let imm20 = (instruction >> 31) & 0x1;
            let imm10_1 = (instruction >> 21) & 0x3FF;
            let imm11 = (instruction >> 20) & 0x1;
            let imm19_12 = (instruction >> 12) & 0xFF;

            let encoded_offset = (imm20 << 20) | (imm19_12 << 12) | (imm11 << 11) | (imm10_1 << 1);
            let offset = sign_extend(encoded_offset, 21);

            let target = cpu.pc.wrapping_add(offset as u64);
            if target & 0x3 != 0 {
                return ExecutionResult::Trap(format!(
                    "Instruction-address-misaligned JAL target: 0x{target:016X}"
                ));
            }
            let return_addr = cpu.pc.wrapping_add(4);
            cpu.pc = target;
            cpu.write_reg(rd, return_addr);
            ExecutionResult::Ok
        }

        // JALR (Jump and Link Register) - Opcode 0x67
        0x67 => {
            if funct3 != 0 {
                return ExecutionResult::Trap(format!("Illegal JALR funct3: 0x{funct3:X}"));
            }
            let imm = ((instruction as i32) >> 20) as i64;
            let base = cpu.read_reg(rs1);
            let target = base.wrapping_add(imm as u64) & !1;
            if target & 0x3 != 0 {
                return ExecutionResult::Trap(format!(
                    "Instruction-address-misaligned JALR target: 0x{target:016X}"
                ));
            }

            let return_addr = cpu.pc.wrapping_add(4);
            cpu.pc = target;
            cpu.write_reg(rd, return_addr);
            ExecutionResult::Ok
        }

        // Branches - Opcode 0x63
        0x63 => {
            let r1 = cpu.read_reg(rs1);
            let r2 = cpu.read_reg(rs2);

            let imm12 = (instruction >> 31) & 0x1;
            let imm10_5 = (instruction >> 25) & 0x3F;
            let imm4_1 = (instruction >> 8) & 0xF;
            let imm11 = (instruction >> 7) & 0x1;

            let encoded_offset = (imm12 << 12) | (imm11 << 11) | (imm10_5 << 5) | (imm4_1 << 1);
            let offset = sign_extend(encoded_offset, 13);

            let condition = match funct3 {
                0x0 => r1 == r2,                   // BEQ
                0x1 => r1 != r2,                   // BNE
                0x4 => (r1 as i64) < (r2 as i64),  // BLT
                0x5 => (r1 as i64) >= (r2 as i64), // BGE
                0x6 => r1 < r2,                    // BLTU
                0x7 => r1 >= r2,                   // BGEU
                _ => {
                    return ExecutionResult::Trap(format!("Unknown branch funct3: 0x{:X}", funct3))
                }
            };

            if condition {
                let target = cpu.pc.wrapping_add(offset as u64);
                if target & 0x3 != 0 {
                    return ExecutionResult::Trap(format!(
                        "Instruction-address-misaligned branch target: 0x{target:016X}"
                    ));
                }
                cpu.pc = target;
            } else {
                cpu.pc = cpu.pc.wrapping_add(4);
            }
            ExecutionResult::Ok
        }

        _ => ExecutionResult::Trap(format!("Unknown control flow opcode: 0x{:X}", opcode)),
    }
}
