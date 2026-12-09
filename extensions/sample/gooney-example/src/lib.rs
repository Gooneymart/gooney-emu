use gooneymart_emu::cpu::CpuState;
use gooneymart_emu::decoder::ExecutionResult;
/// Educational CUSTOM-0 example: GOONEY_ADD.
/// Encoding: R-type fields, funct7=0, funct3=0, opcode=0x0B.
/// Operation: rd = rs1 + rs2 + 0x42.
#[no_mangle]
pub fn execute(instruction: u32, cpu: &mut CpuState) -> ExecutionResult {
    let funct3 = (instruction >> 12) & 0x7;
    let funct7 = (instruction >> 25) & 0x7f;
    if funct3 != 0 || funct7 != 0 {
        return ExecutionResult::Trap(format!(
            "GOONEY_ADD supports funct7=0 and funct3=0; got funct7={funct7:#x}, funct3={funct3:#x}"
        ));
    }

    let rd = ((instruction >> 7) & 0x1F) as usize;
    let rs1 = ((instruction >> 15) & 0x1F) as usize;
    let rs2 = ((instruction >> 20) & 0x1F) as usize;

    let val1 = cpu.read_reg(rs1);
    let val2 = cpu.read_reg(rs2);

    let result = val1.wrapping_add(val2).wrapping_add(0x42);
    cpu.write_reg(rd, result);

    println!(
        "[gooney-example] GOONEY_ADD: x{rd} = 0x{val1:X} + 0x{val2:X} + 0x42 = 0x{result:X}"
    );

    cpu.pc = cpu.pc.wrapping_add(4);
    ExecutionResult::Ok
}
