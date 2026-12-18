use crate::cpu::CpuState;
use crate::decoder::ExecutionResult;

pub fn execute_custom(opcode: u32, instruction: u32, cpu: &mut CpuState) -> ExecutionResult {
    let slot_index = match opcode {
        0x0B => 0,
        0x2B => 1,
        0x5B => 2,
        0x7B => 3,
        _ => {
            return ExecutionResult::Trap(format!(
                "Unknown custom opcode funnel route: 0x{:X}",
                opcode
            ))
        }
    };

    // The built-in custom-0 contract is the default oracle. A connected slot-0
    // educational plugin may still override it for interactive experiments.
    if opcode == 0x0B && cpu.custom_handlers[slot_index].is_none() {
        return super::custom0::execute(instruction, cpu);
    }

    if let Some(handler) = cpu.custom_handlers[slot_index] {
        handler(instruction, cpu)
    } else {
        ExecutionResult::Trap(format!(
            "Unimplemented custom-{} instruction: 0x{:08X}",
            slot_index, instruction
        ))
    }
}
