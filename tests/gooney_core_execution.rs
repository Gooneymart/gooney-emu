use gooneymart_emu::cpu::CpuState;
use gooneymart_emu::decoder::{Decoder, ExecutionResult};
use gooneymart_emu::memory::Memory;
use gooneymart_emu::vm::VirtualMachine;

const BASE: u64 = 0x8000_0000;

fn encode_i(imm: i32, rs1: u32, funct3: u32, rd: u32, opcode: u32) -> u32 {
    (((imm as u32) & 0xFFF) << 20) | (rs1 << 15) | (funct3 << 12) | (rd << 7) | opcode
}

fn encode_b(offset: i32, rs2: u32, rs1: u32, funct3: u32) -> u32 {
    let imm = (offset as u32) & 0x1FFF;
    (((imm >> 12) & 1) << 31)
        | (((imm >> 5) & 0x3F) << 25)
        | (rs2 << 20)
        | (rs1 << 15)
        | (funct3 << 12)
        | (((imm >> 1) & 0xF) << 8)
        | (((imm >> 11) & 1) << 7)
        | 0x63
}

fn encode_j(offset: i32, rd: u32) -> u32 {
    let imm = (offset as u32) & 0x1F_FFFF;
    (((imm >> 20) & 1) << 31)
        | (((imm >> 1) & 0x3FF) << 21)
        | (((imm >> 11) & 1) << 20)
        | (((imm >> 12) & 0xFF) << 12)
        | (rd << 7)
        | 0x6F
}

fn execute(instruction: u32, cpu: &mut CpuState, memory: &mut Memory) -> ExecutionResult {
    Decoder::decode_and_execute(instruction, cpu, memory)
}

#[test]
fn immediate_comparisons_match_rv64i_and_advance_pc() {
    let mut cpu = CpuState::new();
    let mut memory = Memory::new(0x1000, BASE);

    assert_eq!(
        execute(encode_i(10, 0, 0, 1, 0x13), &mut cpu, &mut memory),
        ExecutionResult::Ok
    );
    assert_eq!(
        execute(encode_i(15, 1, 2, 2, 0x13), &mut cpu, &mut memory),
        ExecutionResult::Ok
    );
    assert_eq!(
        execute(encode_i(5, 1, 3, 3, 0x13), &mut cpu, &mut memory),
        ExecutionResult::Ok
    );

    assert_eq!(cpu.read_reg(1), 10);
    assert_eq!(cpu.read_reg(2), 1, "SLTI must compare signed operands");
    assert_eq!(
        cpu.read_reg(3),
        0,
        "SLTIU must compare against sign-extended immediate as unsigned"
    );
    assert_eq!(cpu.pc, BASE + 12);
}

#[test]
fn rv64_immediate_shifts_accept_six_bit_shift_amounts() {
    let mut cpu = CpuState::new();
    let mut memory = Memory::new(0x1000, BASE);
    cpu.write_reg(1, 0x8000_0000_0000_0001);

    assert_eq!(
        execute(encode_i(63, 1, 1, 2, 0x13), &mut cpu, &mut memory),
        ExecutionResult::Ok
    );
    assert_eq!(cpu.read_reg(2), 0x8000_0000_0000_0000);

    assert_eq!(
        execute(encode_i(32, 1, 5, 3, 0x13), &mut cpu, &mut memory),
        ExecutionResult::Ok
    );
    assert_eq!(cpu.read_reg(3), 0x0000_0000_8000_0000);

    let srai_32 = encode_i((0x10 << 6) | 32, 1, 5, 4, 0x13);
    assert_eq!(execute(srai_32, &mut cpu, &mut memory), ExecutionResult::Ok);
    assert_eq!(cpu.read_reg(4), 0xFFFF_FFFF_8000_0000);
}

#[test]
fn reserved_shift_encoding_traps_without_mutating_state() {
    let mut cpu = CpuState::new();
    let mut memory = Memory::new(0x1000, BASE);
    cpu.write_reg(1, 0x55);
    let pc_before = cpu.pc;
    let invalid_slli = encode_i((1 << 6) | 1, 1, 1, 2, 0x13);

    assert!(matches!(
        execute(invalid_slli, &mut cpu, &mut memory),
        ExecutionResult::Trap(_)
    ));
    assert_eq!(cpu.pc, pc_before);
    assert_eq!(cpu.read_reg(2), 0);
}

#[test]
fn negative_branch_and_jal_offsets_return_to_earlier_pc() {
    let mut cpu = CpuState::new();
    let mut memory = Memory::new(0x1000, BASE);
    cpu.pc = BASE + 8;

    assert_eq!(
        execute(encode_b(-8, 2, 1, 0), &mut cpu, &mut memory),
        ExecutionResult::Ok
    );
    assert_eq!(cpu.pc, BASE);

    cpu.pc = BASE + 8;
    assert_eq!(
        execute(encode_j(-8, 5), &mut cpu, &mut memory),
        ExecutionResult::Ok
    );
    assert_eq!(cpu.pc, BASE);
    assert_eq!(cpu.read_reg(5), BASE + 12);
}

#[test]
fn invalid_jalr_funct3_traps_without_changing_pc_or_rd() {
    let mut cpu = CpuState::new();
    let mut memory = Memory::new(0x1000, BASE);
    cpu.write_reg(1, BASE + 0x20);
    let pc_before = cpu.pc;
    let invalid_jalr = encode_i(0, 1, 1, 5, 0x67);

    assert!(matches!(
        execute(invalid_jalr, &mut cpu, &mut memory),
        ExecutionResult::Trap(_)
    ));
    assert_eq!(cpu.pc, pc_before);
    assert_eq!(cpu.read_reg(5), 0);
}

#[test]
fn word_load_sign_extends_and_load_store_advance_pc() {
    let mut cpu = CpuState::new();
    let mut memory = Memory::new(0x1000, BASE);
    cpu.write_reg(1, BASE + 0x100);
    cpu.write_reg(2, 0xDEAD_BEEF);

    assert_eq!(
        execute(0x0020_A023, &mut cpu, &mut memory),
        ExecutionResult::Ok
    ); // SW x2,0(x1)
    assert_eq!(cpu.pc, BASE + 4);
    assert_eq!(memory.read_u32(BASE + 0x100).unwrap(), 0xDEAD_BEEF);

    assert_eq!(
        execute(0x0000_A183, &mut cpu, &mut memory),
        ExecutionResult::Ok
    ); // LW x3,0(x1)
    assert_eq!(cpu.read_reg(3), 0xFFFF_FFFF_DEAD_BEEF);
    assert_eq!(cpu.pc, BASE + 8);
}

#[test]
fn vm_reports_trap_and_timeout_instead_of_success() {
    let mut illegal = VirtualMachine::new(0x1000);
    illegal.load_program(&0u32.to_le_bytes()).unwrap();
    let error = illegal.run(1).unwrap_err();
    assert!(error.contains("0x0000000080000000"));
    assert!(error.contains("Unknown opcode"));

    let mut looping = VirtualMachine::new(0x1000);
    looping.load_program(&0x0000_0013u32.to_le_bytes()).unwrap(); // NOP / ADDI x0,x0,0
    assert!(looping.run(1).unwrap_err().contains("without halting"));
}

#[test]
fn ecall_is_the_runner_halt_convention_and_unsupported_csr_traps() {
    let mut vm = VirtualMachine::new(0x1000);
    vm.load_program(&0x0000_0073u32.to_le_bytes()).unwrap();
    assert!(vm.run(1).is_ok());
    assert_eq!(vm.cpu.pc, BASE);

    let mut cpu = CpuState::new();
    let mut memory = Memory::new(0x1000, BASE);
    let csrrs_cycle = (0xC00 << 20) | (2 << 12) | (1 << 7) | 0x73;
    assert!(matches!(
        execute(csrrs_cycle, &mut cpu, &mut memory),
        ExecutionResult::Trap(_)
    ));
}
