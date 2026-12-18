use crate::bridge::{ActiveSimCore, SimCore};
use crate::commands::cosim::{expected_memory_event, CUSTOM0_STATUS_FLAGS};
use crate::commands::firmware::{is_exit_store, read_raw_image, RESET_PC};
use gooneymart_emu::decoder::ExecutionResult;
use gooneymart_emu::vm::VirtualMachine;
use std::error::Error;
use std::fs;

const IMEM_WORDS: usize = 64;

#[derive(Clone, Copy, Debug)]
struct CycleDrive {
    branch_taken: bool,
    target_pc: Option<u32>,
    stall: bool,
    flush: bool,
    expect_load_use: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CycleObservation {
    fetch_pc: u64,
    wb_commit: bool,
    wb_pc: u64,
    wb_insn: u32,
    wb_rd: u8,
    wb_result: u64,
    wb_reg_write: bool,
    wb_mem_wen: bool,
    wb_mem_ren: bool,
    wb_mem_addr: u64,
    wb_mem_wdata: u64,
    wb_mem_mask: u8,
    flags: u64,
    wb_illegal: bool,
}

pub fn execute(binary_path: &str, schedule_path: &str) -> Result<(), Box<dyn Error>> {
    let firmware = read_raw_image(binary_path)?;
    let schedule = parse_schedule(&fs::read_to_string(schedule_path)?)?;
    validate_image(&firmware)?;
    validate_schedule(&schedule, &firmware)?;

    println!("GOONEY CONTROL-FLOW AND RESET/RELOAD CO-SIMULATION");
    println!(
        "Firmware: {binary_path} ({} instructions)",
        firmware.len() / 4
    );
    println!(
        "Cycle schedule: {schedule_path} ({} cycles)",
        schedule.len()
    );
    println!("Bridge tests: held-reset inactivity, external redirects, retirement lockstep, reload determinism");

    let core = ActiveSimCore;
    unsafe {
        core.init(binary_path);
    }

    let result = (|| {
        verify_load_use_collisions(&core, &firmware, &schedule)?;
        assert_reset(&core, "initial bridge instance")?;
        unsafe {
            core.set_reset(false);
        }
        preload(&core, &firmware);
        let first = run_scenario(&core, &firmware, &schedule)?;

        assert_reset(&core, "same-instance reset/reload")?;
        unsafe {
            core.set_reset(false);
        }
        preload(&core, &firmware);
        let second = run_scenario(&core, &firmware, &schedule)?;
        assert_repeatable(&first, &second, "same-instance reset/reload")?;

        unsafe {
            core.destroy();
            core.init(binary_path);
        }
        assert_reset(&core, "destroy/init reset/reload")?;
        unsafe {
            core.set_reset(false);
        }
        preload(&core, &firmware);
        let third = run_scenario(&core, &firmware, &schedule)?;
        assert_repeatable(&first, &third, "destroy/init reset/reload")?;

        println!(
            "PASS: control-flow schedule matched Gooney; reset/reload traces were deterministic ({} cycles).",
            first.len()
        );
        Ok(())
    })();

    unsafe {
        core.destroy();
    }
    result
}

fn assert_reset(core: &impl SimCore, phase: &str) -> Result<(), Box<dyn Error>> {
    unsafe {
        core.set_reset(true);
    }
    for tick in 1..=2 {
        unsafe {
            core.tick();
        }
        let pc = unsafe { core.get_pc() };
        let commit = unsafe { core.get_wb_commit() };
        let illegal = unsafe { core.get_wb_illegal() };
        let reg_write = unsafe { core.get_wb_reg_write() };
        let mem_wen = unsafe { core.get_mem_wen() };
        let mem_ren = unsafe { core.get_mem_ren() };
        let wb_mem_wen = unsafe { core.get_wb_mem_wen() };
        let wb_mem_ren = unsafe { core.get_wb_mem_ren() };
        let exit_done = unsafe { core.get_wb_exit_done() };
        let flags = unsafe { core.get_eflags() } & CUSTOM0_STATUS_FLAGS;
        let dirty_gpr = (1u8..32).find_map(|index| {
            let value = unsafe { core.get_gpr(index) };
            (value != 0).then_some((index, value))
        });

        if pc != RESET_PC as u64
            || commit
            || illegal
            || reg_write
            || mem_wen
            || mem_ren
            || wb_mem_wen
            || wb_mem_ren
            || exit_done
            || flags != 0
            || dirty_gpr.is_some()
        {
            return Err(format!(
                "RESET DIVERGENCE during {phase}, tick {tick}: pc=0x{pc:08X} expected=0x{RESET_PC:08X}, commit={commit}, reg_write={reg_write}, illegal={illegal}, exit_done={exit_done}, live_mem(wen={mem_wen},ren={mem_ren}), wb_mem(wen={wb_mem_wen},ren={wb_mem_ren}), flags=0x{flags:03X}, first_nonzero_gpr={dirty_gpr:?}"
            )
            .into());
        }
    }
    println!("[reset] {phase}: PC reset; no commits, illegal events, memory effects, or flags");
    Ok(())
}

fn preload(core: &impl SimCore, firmware: &[u8]) {
    for (index, bytes) in firmware.chunks_exact(4).enumerate() {
        let addr = RESET_PC + index as u32 * 4;
        let insn = u32::from_le_bytes(bytes.try_into().expect("four-byte instruction"));
        unsafe {
            core.load_insn(addr, insn);
        }
    }
}

fn run_scenario(
    core: &impl SimCore,
    firmware: &[u8],
    schedule: &[CycleDrive],
) -> Result<Vec<CycleObservation>, Box<dyn Error>> {
    let mut reference = VirtualMachine::new_without_plugins(16 * 1024 * 1024);
    reference.load_program(firmware)?;
    let mut pending_redirect: Option<(u32, bool)> = None;
    let mut observations = Vec::with_capacity(schedule.len());
    let mut retired_arithmetic = false;
    let mut retired_load = false;
    let mut retired_store = false;
    let mut retired_custom0 = [false; 3];

    for (index, drive) in schedule.iter().enumerate() {
        let cycle = index + 1;
        let fetch_pc_before = unsafe { core.get_pc() };
        unsafe {
            core.step(
                drive.branch_taken,
                drive.target_pc.unwrap_or(0),
                drive.stall,
                drive.flush,
            );
        }

        let observation = observe(core);
        if observation.wb_illegal {
            return Err(format!(
                "DIVERGENCE at cycle {cycle}: RTL reported illegal instruction at WB PC=0x{:08X}, instruction=0x{:08X}",
                observation.wb_pc, observation.wb_insn
            )
            .into());
        }

        if drive.branch_taken {
            let target_pc = drive.target_pc.expect("validated redirect target");
            let actual_pc = unsafe { core.get_pc() };
            if actual_pc != target_pc as u64 {
                return Err(format!(
                    "DIVERGENCE at cycle {cycle}: redirect fetch PC=0x{actual_pc:08X}, expected target 0x{target_pc:08X}"
                )
                .into());
            }
            if pending_redirect.is_some() {
                return Err(format!(
                    "invalid schedule: cycle {cycle} redirects again before the previous target retired"
                )
                .into());
            }
            pending_redirect = Some((target_pc, drive.flush));
        }

        if drive.flush {
            let live_wen = unsafe { core.get_mem_wen() };
            let live_ren = unsafe { core.get_mem_ren() };
            if observation.wb_commit
                || observation.wb_reg_write
                || observation.wb_mem_wen
                || observation.wb_mem_ren
                || live_wen
                || live_ren
            {
                return Err(format!(
                    "DIVERGENCE at cycle {cycle}: flush did not suppress side effects (commit={}, reg_write={}, wb_mem(wen={},ren={}), live_mem(wen={live_wen},ren={live_ren}))",
                    observation.wb_commit,
                    observation.wb_reg_write,
                    observation.wb_mem_wen,
                    observation.wb_mem_ren
                )
                .into());
            }
            let expected_flags = reference.cpu.arch_flags & CUSTOM0_STATUS_FLAGS;
            if observation.flags != expected_flags {
                return Err(format!(
                    "DIVERGENCE at cycle {cycle}: flags changed during flush (expected=0x{expected_flags:03X}, RTL=0x{:03X})",
                    observation.flags
                )
                .into());
            }
            if drive.branch_taken {
                reference.cpu.pc = drive.target_pc.expect("validated redirect target") as u64;
            } else {
                let expected_fetch_pc = if drive.stall || drive.expect_load_use {
                    fetch_pc_before
                } else {
                    fetch_pc_before.wrapping_add(4)
                };
                let actual_fetch_pc = unsafe { core.get_pc() };
                if actual_fetch_pc != expected_fetch_pc {
                    return Err(format!(
                        "DIVERGENCE at cycle {cycle}: flush fetch PC=0x{actual_fetch_pc:08X}, expected 0x{expected_fetch_pc:08X}"
                    )
                    .into());
                }
                if pending_redirect.is_some() {
                    return Err(format!(
                        "invalid schedule: flush at cycle {cycle} occurred before the previous redirect target retired"
                    )
                    .into());
                }
                reference.cpu.pc = expected_fetch_pc;
            }
        }

        if observation.wb_commit {
            let target_pc = pending_redirect.map(|(target, _)| target);
            if target_pc == Some(observation.wb_pc as u32) {
                reference.cpu.pc = observation.wb_pc;
            }
            let expected_pc = reference.cpu.pc;
            let expected_insn = reference.memory.read_u32(expected_pc)?;
            if observation.wb_pc != expected_pc || observation.wb_insn != expected_insn {
                return Err(format!(
                    "DIVERGENCE at cycle {cycle}\n\
                     Expected retirement: PC=0x{expected_pc:08X} inst=0x{expected_insn:08X}\n\
                     RTL retirement:      PC=0x{:08X} inst=0x{:08X}\n\
                     Check redirect timing, squashed instructions, or duplicate commits.",
                    observation.wb_pc, observation.wb_insn
                )
                .into());
            }
            let opcode = expected_insn & 0x7f;
            let custom0 = opcode == 0x0b;
            let encoded_rd = ((expected_insn >> 7) & 0x1f) as usize;
            let expected_rd = if opcode == 0x23 || (custom0 && (expected_insn >> 12) & 0x7 == 0) {
                0
            } else {
                encoded_rd
            };
            if observation.wb_rd as usize != expected_rd {
                return Err(format!(
                    "DIVERGENCE at cycle {cycle}: wb_rd=x{} expected=x{expected_rd} for PC=0x{expected_pc:08X}",
                    observation.wb_rd
                )
                .into());
            }

            let expected_mem = expected_memory_event(expected_insn, &reference.cpu);
            let expected_mem_wen = expected_mem.is_some_and(|event| event.write);
            let expected_mem_ren = expected_mem.is_some_and(|event| event.read);
            let mem_mismatch = observation.wb_mem_wen != expected_mem_wen
                || observation.wb_mem_ren != expected_mem_ren
                || expected_mem.is_some_and(|event| {
                    observation.wb_mem_addr != event.address
                        || observation.wb_mem_mask != event.mask
                        || (event.write && observation.wb_mem_wdata != event.write_data)
                });
            if mem_mismatch {
                return Err(format!(
                    "DIVERGENCE at cycle {cycle}: retirement memory event mismatch\n\
                     Expected: {}\n\
                     RTL: read={} write={} addr=0x{:016X} mask=0x{:02X} wdata=0x{:016X}",
                    expected_mem
                        .map(|event| event.describe())
                        .unwrap_or_else(|| "no memory access".into()),
                    observation.wb_mem_ren,
                    observation.wb_mem_wen,
                    observation.wb_mem_addr,
                    observation.wb_mem_mask,
                    observation.wb_mem_wdata
                )
                .into());
            }

            let before_registers = std::array::from_fn(|register| reference.cpu.read_reg(register));
            let before_flags = reference.cpu.arch_flags;

            retired_arithmetic |= matches!(opcode, 0x13 | 0x33 | 0x37 | 0x17);
            retired_load |= opcode == 0x03;
            retired_store |= opcode == 0x23;
            if custom0 {
                let family = ((expected_insn >> 12) & 0x7) as usize;
                if family < retired_custom0.len() {
                    retired_custom0[family] = true;
                }
            }
            let expected_reg_write = if custom0 {
                matches!((expected_insn >> 12) & 0x7, 0b001 | 0b010) && encoded_rd != 0
            } else {
                matches!(
                    opcode,
                    0x03 | 0x13 | 0x17 | 0x1b | 0x33 | 0x37 | 0x3b | 0x67 | 0x6f | 0x73
                ) && encoded_rd != 0
            };
            if observation.wb_reg_write != expected_reg_write {
                return Err(format!(
                    "DIVERGENCE at cycle {cycle}: wb_reg_write={} expected={expected_reg_write} for PC=0x{expected_pc:08X}",
                    observation.wb_reg_write
                )
                .into());
            }

            let is_exit_store = is_exit_store(expected_insn, &reference.cpu);
            if is_exit_store {
                reference.cpu.pc = reference.cpu.pc.wrapping_add(4);
            } else {
                let outcome = reference.step()?;
                if let ExecutionResult::Trap(reason) = outcome {
                    return Err(format!(
                        "Gooney oracle trapped at retirement PC=0x{expected_pc:08X}: {reason}"
                    )
                    .into());
                }
            }
            let expected_result = expected_wb_result(
                expected_insn,
                expected_pc,
                &before_registers,
                before_flags,
                &reference.cpu,
                expected_mem,
            )
            .ok_or_else(|| {
                format!(
                    "no Gooney writeback-result contract for instruction 0x{expected_insn:08X} at PC 0x{expected_pc:08X}"
                )
            })?;
            if observation.wb_result != expected_result {
                return Err(format!(
                    "DIVERGENCE at cycle {cycle}: wb_result expected=0x{expected_result:016X}, RTL=0x{:016X} for PC=0x{expected_pc:08X}",
                    observation.wb_result
                )
                .into());
            }
            let expected_flags = reference.cpu.arch_flags & CUSTOM0_STATUS_FLAGS;
            if observation.flags != expected_flags {
                return Err(format!(
                    "DIVERGENCE at cycle {cycle}: architectural flags expected=0x{expected_flags:03X}, RTL=0x{:03X}",
                    observation.flags
                )
                .into());
            }

            if target_pc == Some(observation.wb_pc as u32) {
                pending_redirect = None;
            }
        }

        observations.push(observation);
    }

    if let Some((target, _)) = pending_redirect {
        return Err(format!(
            "INCOMPLETE: redirect target 0x{target:08X} did not retire within the supplied schedule"
        )
        .into());
    }
    if !(retired_arithmetic && retired_load && retired_store && retired_custom0 == [true; 3]) {
        return Err(format!(
            "INCOMPLETE: retired coverage missing arithmetic={retired_arithmetic}, load={retired_load}, store={retired_store}, custom0_families={retired_custom0:?}"
        )
        .into());
    }
    Ok(observations)
}

fn verify_load_use_collisions(
    core: &impl SimCore,
    firmware: &[u8],
    schedule: &[CycleDrive],
) -> Result<(), Box<dyn Error>> {
    let collision_indices = schedule
        .iter()
        .enumerate()
        .filter_map(|(index, drive)| drive.expect_load_use.then_some(index))
        .collect::<Vec<_>>();
    if collision_indices.is_empty() {
        return Err("schedule must mark at least one expected load-use cycle".into());
    }

    for collision_index in collision_indices {
        let cycle = collision_index + 1;
        assert_reset(core, &format!("load-use calibration for cycle {cycle}"))?;
        unsafe {
            core.set_reset(false);
        }
        preload(core, firmware);

        for (index, drive) in schedule.iter().take(cycle).enumerate() {
            let collision = index == collision_index;
            let controls = if collision {
                CycleDrive {
                    branch_taken: false,
                    target_pc: None,
                    stall: false,
                    flush: false,
                    expect_load_use: false,
                }
            } else {
                *drive
            };
            let before_pc = unsafe { core.get_pc() };
            unsafe {
                core.step(
                    controls.branch_taken,
                    controls.target_pc.unwrap_or(0),
                    controls.stall,
                    controls.flush,
                );
            }
            let after_pc = unsafe { core.get_pc() };
            if collision && before_pc != after_pc {
                return Err(format!(
                    "DIVERGENCE: expected load-use fetch stall at cycle {cycle}, but PC advanced from 0x{before_pc:08X} to 0x{after_pc:08X} when external controls were suppressed"
                )
                .into());
            }
        }
        println!(
            "[load-use] cycle {cycle}: fetch PC held with branch/flush/stall inputs suppressed"
        );
    }
    Ok(())
}

fn observe(core: &impl SimCore) -> CycleObservation {
    unsafe {
        CycleObservation {
            fetch_pc: core.get_pc(),
            wb_commit: core.get_wb_commit(),
            wb_pc: core.get_wb_pc(),
            wb_insn: core.get_inst(),
            wb_rd: core.get_wb_rd(),
            wb_result: core.get_wb_result(),
            wb_reg_write: core.get_wb_reg_write(),
            wb_mem_wen: core.get_wb_mem_wen(),
            wb_mem_ren: core.get_wb_mem_ren(),
            wb_mem_addr: core.get_wb_mem_addr(),
            wb_mem_wdata: core.get_wb_mem_wdata(),
            wb_mem_mask: core.get_wb_mem_wr_mask(),
            flags: core.get_eflags() & CUSTOM0_STATUS_FLAGS,
            wb_illegal: core.get_wb_illegal(),
        }
    }
}

fn expected_wb_result(
    instruction: u32,
    pc: u64,
    before_registers: &[u64; 32],
    before_flags: u64,
    after_cpu: &gooneymart_emu::cpu::CpuState,
    memory: Option<crate::commands::cosim::ExpectedMemoryEvent>,
) -> Option<u64> {
    let opcode = instruction & 0x7f;
    let rd = ((instruction >> 7) & 0x1f) as usize;
    let rs1 = ((instruction >> 15) & 0x1f) as usize;
    let rs2 = ((instruction >> 20) & 0x1f) as usize;

    match opcode {
        0x23 => memory.map(|event| event.address),
        0x0b => match (instruction >> 12) & 0x7 {
            0 => Some(custom0_updflag_result(
                instruction,
                before_registers[rs1],
                before_registers[rs2],
                before_flags,
            )),
            1 if rd == 0 => Some(u64::from(eval_condition(
                ((instruction >> 27) & 0x1f) as u8,
                before_flags,
            ))),
            2 if rd == 0 => {
                let width = 8u32 << ((instruction >> 25) & 0x3);
                let lane = rs2 & 0x7;
                let mask = width_mask(width);
                Some((before_registers[rs1] >> (lane as u32 * width)) & mask)
            }
            1 | 2 => Some(after_cpu.read_reg(rd)),
            _ => None,
        },
        0x03 if rd != 0 => Some(after_cpu.read_reg(rd)),
        0x13 => Some(i_type_result(instruction, before_registers[rs1])),
        0x33 => Some(r_type_result(
            instruction,
            before_registers[rs1],
            before_registers[rs2],
        )),
        0x17 => {
            let immediate = (instruction & 0xffff_f000) as i32 as i64 as u64;
            Some(pc.wrapping_add(immediate))
        }
        0x37 => Some((instruction & 0xffff_f000) as i32 as i64 as u64),
        0x1b | 0x3b | 0x67 | 0x6f | 0x73 if rd != 0 => Some(after_cpu.read_reg(rd)),
        _ => None,
    }
}

fn i_type_result(instruction: u32, left: u64) -> u64 {
    let funct3 = (instruction >> 12) & 0x7;
    let immediate = ((instruction as i32) >> 20) as i64 as u64;
    let shamt = ((instruction >> 20) & 0x3f) as u32;
    match funct3 {
        0 => left.wrapping_add(immediate),
        1 => left.wrapping_shl(shamt),
        2 => u64::from((left as i64) < (immediate as i64)),
        3 => u64::from(left < immediate),
        4 => left ^ immediate,
        5 if (instruction >> 26) & 0x3f == 0x10 => ((left as i64) >> shamt) as u64,
        5 => left >> shamt,
        6 => left | immediate,
        7 => left & immediate,
        _ => 0,
    }
}

fn r_type_result(instruction: u32, left: u64, right: u64) -> u64 {
    let funct3 = (instruction >> 12) & 0x7;
    let subtract_or_arithmetic = (instruction >> 25) & 0x7f == 0x20;
    match funct3 {
        0 if subtract_or_arithmetic => left.wrapping_sub(right),
        0 => left.wrapping_add(right),
        1 => left.wrapping_shl((right & 0x3f) as u32),
        2 => u64::from((left as i64) < (right as i64)),
        3 => u64::from(left < right),
        4 => left ^ right,
        5 if subtract_or_arithmetic => ((left as i64) >> (right & 0x3f)) as u64,
        5 => left >> (right & 0x3f),
        6 => left | right,
        7 => left & right,
        _ => 0,
    }
}

fn custom0_updflag_result(instruction: u32, raw_a: u64, raw_b: u64, flags: u64) -> u64 {
    let width = 8u32 << ((instruction >> 25) & 0x3);
    let mask = width_mask(width);
    let a = raw_a & mask;
    let b = raw_b & mask;
    let carry = u64::from(flags & 1 != 0);
    let subop = (instruction >> 27) & 0x1f;
    let count = ((raw_b & 0x3f) % width as u64) as u32;

    match subop {
        0 => a.wrapping_add(b) & mask,
        1 => a.wrapping_add(b).wrapping_add(carry) & mask,
        2 => a.wrapping_sub(b) & mask,
        3 => a.wrapping_sub(b).wrapping_sub(carry) & mask,
        4 => a & b,
        5 => a | b,
        6 => a ^ b,
        7 => a.wrapping_add(1) & mask,
        8 => a.wrapping_sub(1) & mask,
        9 if count == 0 => a,
        9 => a.wrapping_shl(count) & mask,
        10 if count == 0 => a,
        10 => a >> count,
        11 if count == 0 => a,
        11 => (sign_extend_width(a, width) >> count) as u64 & mask,
        12 if count == 0 => a,
        12 => (a << count | a >> (width - count)) & mask,
        13 if count == 0 => a,
        13 => (a >> count | a << (width - count)) & mask,
        _ => 0,
    }
}

fn eval_condition(condition: u8, flags: u64) -> bool {
    let cf = flags & (1 << 0) != 0;
    let pf = flags & (1 << 2) != 0;
    let zf = flags & (1 << 6) != 0;
    let sf = flags & (1 << 7) != 0;
    let of = flags & (1 << 11) != 0;
    match condition {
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

fn width_mask(width: u32) -> u64 {
    if width == 64 {
        u64::MAX
    } else {
        (1u64 << width) - 1
    }
}

fn sign_extend_width(value: u64, width: u32) -> i64 {
    let sign_bit = 1u64 << (width - 1);
    if value & sign_bit == 0 {
        value as i64
    } else {
        (value | !width_mask(width)) as i64
    }
}

fn assert_repeatable(
    first: &[CycleObservation],
    repeated: &[CycleObservation],
    phase: &str,
) -> Result<(), Box<dyn Error>> {
    if first != repeated {
        let cycle = first
            .iter()
            .zip(repeated)
            .position(|(left, right)| left != right)
            .map(|index| index + 1)
            .unwrap_or(first.len().min(repeated.len()) + 1);
        return Err(format!(
            "DIVERGENCE: {phase} differs from first run at cycle {cycle} (first length {}, repeated length {})",
            first.len(),
            repeated.len()
        )
        .into());
    }
    println!(
        "[repeatability] {phase}: {} cycle observations matched",
        first.len()
    );
    Ok(())
}

fn validate_image(firmware: &[u8]) -> Result<(), Box<dyn Error>> {
    let words = firmware.len() / 4;
    if words > IMEM_WORDS {
        return Err(format!(
            "control-flow image has {words} instructions; HDL instruction memory holds {IMEM_WORDS}"
        )
        .into());
    }
    let instructions = firmware
        .chunks_exact(4)
        .map(|word| u32::from_le_bytes(word.try_into().expect("four-byte instruction")))
        .collect::<Vec<_>>();
    let has_arithmetic = instructions
        .iter()
        .any(|insn| matches!(insn & 0x7f, 0x13 | 0x33 | 0x37 | 0x17));
    let has_load = instructions.iter().any(|insn| insn & 0x7f == 0x03);
    let has_store = instructions.iter().any(|insn| insn & 0x7f == 0x23);
    let has_updflag = instructions
        .iter()
        .any(|insn| insn & 0x7f == 0x0b && (insn >> 12) & 0x7 == 0);
    let has_evalcond = instructions
        .iter()
        .any(|insn| insn & 0x7f == 0x0b && (insn >> 12) & 0x7 == 1);
    let has_subreg = instructions
        .iter()
        .any(|insn| insn & 0x7f == 0x0b && (insn >> 12) & 0x7 == 2);
    if !(has_arithmetic && has_load && has_store && has_updflag && has_evalcond && has_subreg) {
        return Err(
            "image must include arithmetic, load/store, and custom-0 UPDFLAG/EVALCOND/SUBREG instructions"
                .into(),
        );
    }
    Ok(())
}

fn validate_schedule(schedule: &[CycleDrive], firmware: &[u8]) -> Result<(), Box<dyn Error>> {
    let has_sequential = schedule
        .iter()
        .any(|drive| !drive.branch_taken && !drive.flush);
    let has_flush_redirect = schedule
        .iter()
        .any(|drive| drive.branch_taken && drive.flush);
    let has_redirect_without_flush = schedule
        .iter()
        .any(|drive| drive.branch_taken && !drive.flush);
    let has_hazard_flush_redirect = schedule
        .iter()
        .any(|drive| drive.expect_load_use && drive.branch_taken && drive.flush);
    let has_hazard_redirect = schedule
        .iter()
        .any(|drive| drive.expect_load_use && drive.branch_taken && !drive.flush);
    let has_hazard_flush_only = schedule
        .iter()
        .any(|drive| drive.expect_load_use && !drive.branch_taken && drive.flush);
    if !(has_sequential
        && has_flush_redirect
        && has_redirect_without_flush
        && has_hazard_flush_redirect
        && has_hazard_redirect
        && has_hazard_flush_only)
    {
        return Err(
            "schedule must include sequential cycles, both redirect modes, and load-use collisions with branch+flush, branch-only, and flush-only"
                .into(),
        );
    }
    if schedule
        .iter()
        .any(|drive| drive.expect_load_use && drive.stall)
    {
        return Err("load-use calibration cycles cannot assert external stall".into());
    }
    for drive in schedule.iter().filter(|drive| drive.branch_taken) {
        let target = drive.target_pc.expect("validated redirect target");
        let end = RESET_PC + firmware.len() as u32;
        if target < RESET_PC || target >= end || (target - RESET_PC) % 4 != 0 {
            return Err(format!(
                "redirect target 0x{target:08X} must be aligned and point into the loaded image"
            )
            .into());
        }
    }
    Ok(())
}

fn parse_schedule(text: &str) -> Result<Vec<CycleDrive>, Box<dyn Error>> {
    let mut lines = text.lines().enumerate().filter_map(|(index, line)| {
        let line = line.trim();
        (!line.is_empty() && !line.starts_with('#')).then_some((index + 1, line))
    });
    let (header_line, header) = lines.next().ok_or("cycle schedule is empty")?;
    if header != "cycle,branch_taken,target_pc,stall,flush,expect_load_use" {
        return Err(format!(
            "schedule line {header_line}: expected cycle,branch_taken,target_pc,stall,flush,expect_load_use"
        )
        .into());
    }
    let mut schedule = Vec::new();
    for (line_number, line) in lines {
        let fields = line.split(',').map(str::trim).collect::<Vec<_>>();
        if fields.len() != 6 {
            return Err(format!(
                "schedule line {line_number}: expected 6 CSV fields, got {}",
                fields.len()
            )
            .into());
        }
        let cycle = fields[0].parse::<usize>()?;
        if cycle != schedule.len() + 1 {
            return Err(format!(
                "schedule line {line_number}: cycle numbers must be contiguous from 1, expected {}, got {cycle}",
                schedule.len() + 1
            )
            .into());
        }
        let branch_taken = parse_bool(fields[1], line_number, "branch_taken")?;
        let target_pc = if fields[2].is_empty() {
            None
        } else {
            Some(parse_u32(fields[2])?)
        };
        let stall = parse_bool(fields[3], line_number, "stall")?;
        let flush = parse_bool(fields[4], line_number, "flush")?;
        let expect_load_use = parse_bool(fields[5], line_number, "expect_load_use")?;
        if branch_taken != target_pc.is_some() {
            return Err(format!(
                "schedule line {line_number}: target_pc is required only when branch_taken=1"
            )
            .into());
        }
        schedule.push(CycleDrive {
            branch_taken,
            target_pc,
            stall,
            flush,
            expect_load_use,
        });
    }
    if schedule.is_empty() {
        return Err("cycle schedule has no stimulus rows".into());
    }
    Ok(schedule)
}

fn parse_bool(value: &str, line: usize, field: &str) -> Result<bool, Box<dyn Error>> {
    match value {
        "0" | "false" => Ok(false),
        "1" | "true" => Ok(true),
        _ => Err(format!("schedule line {line}: {field} must be 0/1 or false/true").into()),
    }
}

fn parse_u32(value: &str) -> Result<u32, Box<dyn Error>> {
    let (digits, radix) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
        .map_or((value, 10), |digits| (digits, 16));
    Ok(u32::from_str_radix(digits, radix)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cycle_schedule_with_hex_target_and_comments() {
        let schedule = parse_schedule(
            "# comments allowed\ncycle,branch_taken,target_pc,stall,flush,expect_load_use\n1,0,,0,0,0\n2,1,0x80000010,0,1,1\n",
        )
        .unwrap();
        assert_eq!(schedule.len(), 2);
        assert!(!schedule[0].branch_taken);
        assert_eq!(schedule[1].target_pc, Some(RESET_PC + 0x10));
        assert!(schedule[1].flush);
        assert!(schedule[1].expect_load_use);
    }

    #[test]
    fn rejects_non_contiguous_cycle_numbers() {
        let result = parse_schedule(
            "cycle,branch_taken,target_pc,stall,flush,expect_load_use\n1,0,,0,0,0\n3,0,,0,0,0\n",
        );
        assert!(result.is_err());
    }

    #[test]
    fn rejects_redirect_without_target() {
        let result = parse_schedule(
            "cycle,branch_taken,target_pc,stall,flush,expect_load_use\n1,1,,0,1,0\n",
        );
        assert!(result.is_err());
    }
}
