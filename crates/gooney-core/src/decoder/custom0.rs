//! Architectural oracle for the project's custom-0 instruction contract.
use crate::cpu::CpuState;
use crate::decoder::ExecutionResult;

pub const CF: u64 = 1 << 0;
pub const PF: u64 = 1 << 2;
pub const AF: u64 = 1 << 4;
pub const ZF: u64 = 1 << 6;
pub const SF: u64 = 1 << 7;
pub const OF: u64 = 1 << 11;
const STATUS_FLAGS: u64 = CF | PF | AF | ZF | SF | OF;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum UpdFlagOp {
    Add = 0,
    Adc = 1,
    Sub = 2,
    Sbb = 3,
    And = 4,
    Or = 5,
    Xor = 6,
    Inc = 7,
    Dec = 8,
    Shl = 9,
    Shr = 10,
    Sar = 11,
    Rol = 12,
    Ror = 13,
}

/// Execute a custom-0 instruction. Reserved encodings trap without changing
/// PC or architectural state.
pub fn execute(instruction: u32, cpu: &mut CpuState) -> ExecutionResult {
    let rd = ((instruction >> 7) & 0x1f) as usize;
    let rs1 = ((instruction >> 15) & 0x1f) as usize;
    let rs2 = ((instruction >> 20) & 0x1f) as usize;
    let funct3 = (instruction >> 12) & 0x7;
    let funct7 = (instruction >> 25) & 0x7f;
    let width_code = (funct7 & 0x3) as u32;
    let subop = (funct7 >> 2) as u8;

    match funct3 {
        0b000 => {
            if rd != 0 {
                return illegal(instruction, "UPDFLAG requires rd=x0");
            }
            let Some(op) = decode_updflag(subop) else {
                return illegal(instruction, "unknown UPDFLAG sub-op");
            };
            let width = 8 * (1u32 << width_code);
            if matches!(op, UpdFlagOp::Inc | UpdFlagOp::Dec) && rs2 != 0 {
                return illegal(instruction, "INC/DEC require rs2=x0");
            }
            update_flags(op, width, cpu.read_reg(rs1), cpu.read_reg(rs2), cpu);
        }
        0b001 => {
            if width_code != 0 || rs1 != 0 || rs2 != 0 || subop > 15 {
                return illegal(instruction, "reserved EVALCOND encoding");
            }
            let value = u64::from(eval_condition(subop, cpu.arch_flags));
            if rd != 0 {
                cpu.write_reg(rd, value);
            }
        }
        0b010 => {
            if subop != 0 || rs2 & 0b11000 != 0 {
                return illegal(instruction, "reserved SUBREG encoding");
            }
            let width = 8 * (1u32 << width_code);
            let lane = rs2 & 0b111;
            let lane_count = 64 / width;
            if lane >= lane_count as usize {
                return illegal(instruction, "SUBREG lane index is out of range");
            }
            let mask = width_mask(width);
            let value = (cpu.read_reg(rs1) >> (lane as u32 * width)) & mask;
            if rd != 0 {
                cpu.write_reg(rd, value);
            }
        }
        _ => return illegal(instruction, "unsupported custom-0 family"),
    }

    cpu.pc = cpu.pc.wrapping_add(4);
    ExecutionResult::Ok
}

fn decode_updflag(id: u8) -> Option<UpdFlagOp> {
    Some(match id {
        0 => UpdFlagOp::Add,
        1 => UpdFlagOp::Adc,
        2 => UpdFlagOp::Sub,
        3 => UpdFlagOp::Sbb,
        4 => UpdFlagOp::And,
        5 => UpdFlagOp::Or,
        6 => UpdFlagOp::Xor,
        7 => UpdFlagOp::Inc,
        8 => UpdFlagOp::Dec,
        9 => UpdFlagOp::Shl,
        10 => UpdFlagOp::Shr,
        11 => UpdFlagOp::Sar,
        12 => UpdFlagOp::Rol,
        13 => UpdFlagOp::Ror,
        _ => return None,
    })
}

fn update_flags(op: UpdFlagOp, width: u32, raw_a: u64, raw_b: u64, cpu: &mut CpuState) {
    let mask = width_mask(width);
    let a = raw_a & mask;
    let b = raw_b & mask;
    let old_flags = cpu.arch_flags;
    let old_cf = u64::from(old_flags & CF != 0);
    let mut updated = 0;
    let mut update_mask: u64;

    match op {
        UpdFlagOp::Add | UpdFlagOp::Adc => {
            let carry_in = if op == UpdFlagOp::Adc { old_cf } else { 0 };
            let sum = a as u128 + b as u128 + carry_in as u128;
            let result = (sum as u64) & mask;
            let signed_sum = signed_value(a, width) + signed_value(b, width) + carry_in as i128;
            updated |= common_flags(result, width);
            updated |= if sum > mask as u128 { CF } else { 0 };
            updated |= if (a & 0xf) + (b & 0xf) + carry_in > 0xf {
                AF
            } else {
                0
            };
            updated |= if signed_overflow(signed_sum, width) {
                OF
            } else {
                0
            };
            update_mask = STATUS_FLAGS;
        }
        UpdFlagOp::Sub | UpdFlagOp::Sbb => {
            let borrow_in = if op == UpdFlagOp::Sbb { old_cf } else { 0 };
            let rhs = b as u128 + borrow_in as u128;
            let result = a.wrapping_sub(rhs as u64) & mask;
            let signed_diff = signed_value(a, width) - signed_value(b, width) - borrow_in as i128;
            updated |= common_flags(result, width);
            updated |= if (a as u128) < rhs { CF } else { 0 };
            updated |= if (a & 0xf) < (b & 0xf) + borrow_in {
                AF
            } else {
                0
            };
            updated |= if signed_overflow(signed_diff, width) {
                OF
            } else {
                0
            };
            update_mask = STATUS_FLAGS;
        }
        UpdFlagOp::And | UpdFlagOp::Or | UpdFlagOp::Xor => {
            let result = match op {
                UpdFlagOp::And => a & b,
                UpdFlagOp::Or => a | b,
                _ => a ^ b,
            } & mask;
            updated |= common_flags(result, width);
            // Logical operations clear CF/OF and preserve AF.
            update_mask = CF | PF | ZF | SF | OF;
        }
        UpdFlagOp::Inc | UpdFlagOp::Dec => {
            let sign_bit = 1u64 << (width - 1);
            let (result, auxiliary, overflow) = if op == UpdFlagOp::Inc {
                (
                    a.wrapping_add(1) & mask,
                    (a & 0xf) == 0xf,
                    a == sign_bit - 1,
                )
            } else {
                (a.wrapping_sub(1) & mask, (a & 0xf) == 0, a == sign_bit)
            };
            updated |= common_flags(result, width);
            updated |= if auxiliary { AF } else { 0 };
            updated |= if overflow { OF } else { 0 };
            update_mask = PF | AF | ZF | SF | OF;
        }
        UpdFlagOp::Shl | UpdFlagOp::Shr | UpdFlagOp::Sar => {
            let count = ((raw_b & 0x3f) % width as u64) as u32;
            if count == 0 {
                return;
            }
            let result = match op {
                UpdFlagOp::Shl => (a << count) & mask,
                UpdFlagOp::Shr => a >> count,
                _ => (signed_value(a, width) >> count) as u64 & mask,
            };
            let carry = match op {
                UpdFlagOp::Shl => (a >> (width - count)) & 1,
                _ => (a >> (count - 1)) & 1,
            };
            updated |= common_flags(result, width);
            updated |= if carry != 0 { CF } else { 0 };
            update_mask = CF | PF | ZF | SF;
            if count == 1 {
                let overflow = match op {
                    UpdFlagOp::Shl => ((result >> (width - 1)) & 1) ^ carry,
                    UpdFlagOp::Shr => (a >> (width - 1)) & 1,
                    _ => 0,
                };
                updated |= if overflow != 0 { OF } else { 0 };
                update_mask |= OF;
            }
        }
        UpdFlagOp::Rol | UpdFlagOp::Ror => {
            let count = ((raw_b & 0x3f) % width as u64) as u32;
            if count == 0 {
                return;
            }
            let result = if op == UpdFlagOp::Rol {
                ((a << count) | (a >> (width - count))) & mask
            } else {
                ((a >> count) | (a << (width - count))) & mask
            };
            let carry = if op == UpdFlagOp::Rol {
                result & 1
            } else {
                (result >> (width - 1)) & 1
            };
            updated |= if carry != 0 { CF } else { 0 };
            update_mask = CF;
            if count == 1 {
                let msb = (result >> (width - 1)) & 1;
                let overflow = if op == UpdFlagOp::Rol {
                    msb ^ carry
                } else {
                    msb ^ ((result >> (width - 2)) & 1)
                };
                updated |= if overflow != 0 { OF } else { 0 };
                update_mask |= OF;
            }
        }
    }

    cpu.arch_flags = (old_flags & !update_mask) | (updated & update_mask);
}

fn common_flags(result: u64, width: u32) -> u64 {
    let mut flags = 0;
    if result == 0 {
        flags |= ZF;
    }
    if ((result >> (width - 1)) & 1) != 0 {
        flags |= SF;
    }
    if (result as u8).count_ones() % 2 == 0 {
        flags |= PF;
    }
    flags
}

fn width_mask(width: u32) -> u64 {
    if width == 64 {
        u64::MAX
    } else {
        (1u64 << width) - 1
    }
}

fn signed_value(value: u64, width: u32) -> i128 {
    let sign = 1u64 << (width - 1);
    if value & sign == 0 {
        value as i128
    } else {
        value as i128 - (1i128 << width)
    }
}

fn signed_overflow(value: i128, width: u32) -> bool {
    let bound = 1i128 << (width - 1);
    value < -bound || value >= bound
}

fn eval_condition(id: u8, flags: u64) -> bool {
    let cf = flags & CF != 0;
    let pf = flags & PF != 0;
    let zf = flags & ZF != 0;
    let sf = flags & SF != 0;
    let of = flags & OF != 0;
    match id {
        0 => of,
        1 => !of,
        2 => cf,
        3 => !cf,
        4 => zf,
        5 => !zf,
        6 => cf || zf,
        7 => !cf && !zf,
        8 => sf,
        9 => !sf,
        10 => pf,
        11 => !pf,
        12 => sf != of,
        13 => sf == of,
        14 => zf || sf != of,
        15 => !zf && sf == of,
        _ => false,
    }
}

fn illegal(instruction: u32, reason: &str) -> ExecutionResult {
    ExecutionResult::Trap(format!(
        "Illegal custom-0 instruction 0x{instruction:08X}: {reason}"
    ))
}
