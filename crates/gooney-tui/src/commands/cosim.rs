use crate::bridge::{ActiveSimCore, SimCore};
use crate::commands::firmware::{is_exit_store, read_raw_image, EXIT_ADDR, RESET_PC};
use gooneymart_emu::decoder::ExecutionResult;
use gooneymart_emu::vm::VirtualMachine;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

// Compare only the six flags defined by the custom-0 contract. The RTL packs
// reserved EFLAGS bit 1 as one, which is outside the Gooney architectural state.
pub(super) const CUSTOM0_STATUS_FLAGS: u64 =
    (1 << 0) | (1 << 2) | (1 << 4) | (1 << 6) | (1 << 7) | (1 << 11);

pub fn execute(
    firmware_path: &str,
    cycle_budget: usize,
    retirement_limit: Option<usize>,
    fault_drain_cycles: usize,
    fault_flush_only: bool,
    fault_recovery_pc: Option<u32>,
) -> Result<(), Box<dyn Error>> {
    if cycle_budget == 0 {
        return Err("simulation cycle budget must be greater than zero".into());
    }
    if retirement_limit == Some(0) {
        return Err("retirement limit must be greater than zero".into());
    }
    let firmware = read_raw_image(firmware_path)?;
    if let Some(target_pc) = fault_recovery_pc {
        let offset = target_pc.checked_sub(RESET_PC).ok_or_else(|| {
            format!("fault recovery PC 0x{target_pc:08X} is below reset address 0x{RESET_PC:08X}")
        })? as usize;
        if target_pc & 3 != 0 || offset + 4 > firmware.len() {
            return Err(format!(
                "fault recovery PC 0x{target_pc:08X} must be aligned and point to a word in the loaded firmware image"
            ).into());
        }
    }

    let mut reference = VirtualMachine::new_without_plugins(16 * 1024 * 1024);
    reference
        .load_program(&firmware)
        .map_err(|e| format!("reference model could not load firmware: {e}"))?;

    println!("==================================================================");
    println!("GOONEY RTL / SOFTWARE LOCKSTEP CO-SIMULATION");
    println!(
        "Firmware: {firmware_path} ({} instructions)",
        firmware.len() / 4
    );
    println!("RTL cycle budget: {cycle_budget}");
    println!("Oracle: Gooney RV64I software model");
    println!("Checks: WB retirement and illegal events, PC/instruction, GPR results, flags, and memory effects");
    match retirement_limit {
        Some(limit) => println!("Completion: {limit} matching WB retirements"),
        None => println!("Completion: retired WB exit sentinel or matched illegal event"),
    }
    println!("==================================================================\n");

    let core = ActiveSimCore;
    unsafe {
        core.init(firmware_path);
    }
    // The bridge holds reset during initialization. Preload exactly the same
    // little-endian 32-bit words used by the software reference model.
    for (index, bytes) in firmware.chunks_exact(4).enumerate() {
        let addr = RESET_PC + (index as u32) * 4;
        let insn = u32::from_le_bytes(bytes.try_into().expect("four-byte chunk"));
        unsafe {
            core.load_insn(addr, insn);
        }
    }

    let result = run_lockstep(
        &core,
        &mut reference,
        &firmware,
        cycle_budget,
        retirement_limit,
        fault_drain_cycles,
        fault_flush_only,
        fault_recovery_pc,
    );
    unsafe {
        core.destroy();
    }
    result.map(|_| ())
}

pub(super) fn run_generated_image(
    firmware: &[u8],
    cycle_budget: usize,
    retirement_limit: usize,
    fault_recovery_pc: Option<u32>,
    artifact_root: &Path,
    observations: &mut LockstepObservations,
) -> Result<(), Box<dyn Error>> {
    if firmware.is_empty() || firmware.len() % 4 != 0 {
        return Err("generated image must contain whole 32-bit instructions".into());
    }

    let mut reference = VirtualMachine::new_without_plugins(16 * 1024 * 1024);
    reference
        .load_program(firmware)
        .map_err(|error| format!("reference model could not load generated image: {error}"))?;
    let core = ActiveSimCore;
    unsafe {
        core.init("");
        for (index, bytes) in firmware.chunks_exact(4).enumerate() {
            let address = RESET_PC + index as u32 * 4;
            let instruction = u32::from_le_bytes(bytes.try_into().expect("four-byte chunk"));
            core.load_insn(address, instruction);
        }
    }

    let result = run_lockstep_with_artifact_root(
        &core,
        &mut reference,
        cycle_budget,
        Some(retirement_limit),
        5,
        false,
        fault_recovery_pc,
        firmware,
        true,
        artifact_root,
        observations,
    );
    unsafe {
        core.destroy();
    }
    result
}

fn run_lockstep(
    core: &impl SimCore,
    reference: &mut VirtualMachine,
    firmware: &[u8],
    cycle_budget: usize,
    retirement_limit: Option<usize>,
    fault_drain_cycles: usize,
    fault_flush_only: bool,
    fault_recovery_pc: Option<u32>,
) -> Result<LockstepObservations, Box<dyn Error>> {
    let artifact_root = std::env::var_os("GOONEY_COSIM_ARTIFACT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("cosim-artifacts"));
    let mut observations = LockstepObservations::default();
    run_lockstep_with_artifact_root(
        core,
        reference,
        cycle_budget,
        retirement_limit,
        fault_drain_cycles,
        fault_flush_only,
        fault_recovery_pc,
        firmware,
        false,
        &artifact_root,
        &mut observations,
    )
    .map(|()| observations)
}

fn run_lockstep_with_artifact_root(
    core: &impl SimCore,
    reference: &mut VirtualMachine,
    cycle_budget: usize,
    retirement_limit: Option<usize>,
    fault_drain_cycles: usize,
    fault_flush_only: bool,
    fault_recovery_pc: Option<u32>,
    firmware: &[u8],
    quiet: bool,
    artifact_root: &Path,
    observations: &mut LockstepObservations,
) -> Result<(), Box<dyn Error>> {
    let mut trace = Vec::new();
    let result = run_lockstep_inner(
        core,
        reference,
        cycle_budget,
        retirement_limit,
        fault_drain_cycles,
        fault_flush_only,
        fault_recovery_pc,
        &mut trace,
        observations,
        quiet,
    );
    match result {
        Ok(()) => Ok(()),
        Err(error) => {
            let snapshot = ArchitecturalSnapshot::capture(core, reference);
            match persist_failure_artifacts(
                artifact_root,
                &error.to_string(),
                &snapshot,
                &trace,
                Some(firmware),
            ) {
                Ok(path) => Err(format!(
                    "{error}\nCosimulation diagnostics saved to {}",
                    path.display()
                )
                .into()),
                Err(save_error) => Err(format!(
                    "{error}\nFailed to save cosimulation diagnostics under {}: {save_error}",
                    artifact_root.display()
                )
                .into()),
            }
        }
    }
}

fn run_lockstep_inner(
    core: &impl SimCore,
    reference: &mut VirtualMachine,
    cycle_budget: usize,
    retirement_limit: Option<usize>,
    fault_drain_cycles: usize,
    fault_flush_only: bool,
    fault_recovery_pc: Option<u32>,
    trace: &mut Vec<String>,
    observations: &mut LockstepObservations,
    quiet: bool,
) -> Result<(), Box<dyn Error>> {
    let mut retirements = 0usize;
    let mut custom_hits = 0usize;
    let mut exit_store_retired = false;
    let mut finished = false;
    let mut matched_illegal = false;
    let mut recovery_used = false;
    let mut cycles = 0usize;
    let mut last_matching_retirement: Option<String> = None;

    while cycles < cycle_budget {
        cycles += 1;
        let cycle = cycles;
        let fetch_pc_before = unsafe { core.get_pc() };
        unsafe {
            core.step(false, 0, false, false);
        }
        if unsafe { core.get_pc() } == fetch_pc_before {
            observations.fetch_pc_hold_cycles += 1;
        }
        trace.push(cycle_trace(core, cycle));

        if unsafe { core.get_wb_illegal() } {
            observations.illegal_events += 1;
            if recovery_used {
                return Err(format!(
                    "DIVERGENCE: a second illegal instruction was reported after recovery at PC=0x{:08X}, inst=0x{:08X}",
                    unsafe { core.get_wb_pc() },
                    unsafe { core.get_inst() }
                ).into());
            }
            let rtl_pc = unsafe { core.get_wb_pc() };
            let rtl_inst = unsafe { core.get_inst() };
            let expected_pc = reference.cpu.pc;
            let expected_inst = reference.memory.read_u32(expected_pc).map_err(|e| {
                format!("reference fetch failed at illegal event PC 0x{expected_pc:016X}: {e}")
            })?;

            if rtl_pc != expected_pc || rtl_inst != expected_inst {
                let field = if rtl_pc != expected_pc {
                    "illegal-event PC"
                } else {
                    "illegal-event instruction"
                };
                let expected = if rtl_pc != expected_pc {
                    format!("0x{expected_pc:016X}")
                } else {
                    format!("0x{expected_inst:08X}")
                };
                let actual = if rtl_pc != expected_pc {
                    format!("0x{rtl_pc:016X}")
                } else {
                    format!("0x{rtl_inst:08X}")
                };
                return Err(format!(
                    "DIVERGENCE at RTL cycle {cycle}, after {retirements} matching retirements\n\
                     Field: {field}\n\
                     Expected: {expected}\n\
                     RTL:      {actual}\n\
                     Reference fault instruction: PC=0x{expected_pc:016X} inst=0x{expected_inst:08X}\n\
                     RTL fault event:             PC=0x{rtl_pc:016X} inst=0x{rtl_inst:08X}"
                ).into());
            }

            let wb_commit = unsafe { core.get_wb_commit() };
            let wb_reg_write = unsafe { core.get_wb_reg_write() };
            let wb_mem_wen = unsafe { core.get_wb_mem_wen() };
            let wb_mem_ren = unsafe { core.get_wb_mem_ren() };
            let mem_wen = unsafe { core.get_mem_wen() };
            let mem_ren = unsafe { core.get_mem_ren() };
            let mem_addr = unsafe { core.get_mem_addr() };
            let mem_wdata = unsafe { core.get_mem_wdata() };
            let mut violations = Vec::new();
            if wb_commit {
                violations.push("wb_commit=1".to_string());
            }
            if wb_reg_write {
                violations.push("wb_reg_write=1".to_string());
            }
            if wb_mem_wen || wb_mem_ren {
                violations.push(format!(
                    "WB memory event asserted (wen={wb_mem_wen}, ren={wb_mem_ren})"
                ));
            }
            if mem_wen || mem_ren {
                violations.push(format!(
                    "live MEM bus asserted (wen={mem_wen}, ren={mem_ren}, addr=0x{mem_addr:016X}, wdata=0x{mem_wdata:016X})"
                ));
            }
            let expected_flags = reference.cpu.arch_flags & CUSTOM0_STATUS_FLAGS;
            let rtl_flags = unsafe { core.get_eflags() } & CUSTOM0_STATUS_FLAGS;
            if rtl_flags != expected_flags {
                violations.push(format!(
                    "flags changed (expected=0x{expected_flags:016X}, RTL=0x{rtl_flags:016X})"
                ));
            }

            let before_pc = reference.cpu.pc;
            let before_regs = reference.cpu.regs;
            let before_flags = reference.cpu.arch_flags;
            let outcome = reference.step().map_err(|e| {
                format!("reference execution failed at illegal event PC 0x{expected_pc:016X}: {e}")
            })?;
            let trap_reason = match outcome {
                ExecutionResult::Trap(reason) => reason,
                _ => {
                    return Err(format!(
                        "DIVERGENCE at RTL cycle {cycle}: RTL marked PC=0x{rtl_pc:016X} inst=0x{rtl_inst:08X} illegal, but Gooney did not trap"
                    ).into());
                }
            };
            if reference.cpu.pc != before_pc
                || reference.cpu.regs != before_regs
                || reference.cpu.arch_flags != before_flags
            {
                return Err(format!(
                    "Gooney trap handling mutated architectural state at PC=0x{expected_pc:016X} inst=0x{expected_inst:08X}"
                ).into());
            }

            if !violations.is_empty() {
                return Err(format!(
                    "DIVERGENCE at RTL cycle {cycle}, illegal instruction PC=0x{rtl_pc:016X} inst=0x{rtl_inst:08X}: {}",
                    violations.join("; ")
                ).into());
            }

            if !quiet {
                println!(
                    "[illegal] PC=0x{rtl_pc:016X} inst=0x{rtl_inst:08X}; WB commit/write and memory effects suppressed; flags unchanged. Gooney trap matched: {trap_reason}"
                );
            }
            matched_illegal = true;

            let baseline_flags = unsafe { core.get_eflags() } & CUSTOM0_STATUS_FLAGS;
            for drain_index in 0..fault_drain_cycles {
                if cycles >= cycle_budget {
                    return Err(format!(
                        "INCOMPLETE: cycle budget exhausted during illegal-fault drain after {drain_index} of {fault_drain_cycles} requested cycles"
                    ).into());
                }
                cycles += 1;
                unsafe { core.step(false, 0, false, false) };
                trace.push(cycle_trace(core, cycles));
                let commit = unsafe { core.get_wb_commit() };
                let reg_write = unsafe { core.get_wb_reg_write() };
                let wb_wen = unsafe { core.get_wb_mem_wen() };
                let wb_ren = unsafe { core.get_wb_mem_ren() };
                let live_wen = unsafe { core.get_mem_wen() };
                let live_ren = unsafe { core.get_mem_ren() };
                let flags = unsafe { core.get_eflags() } & CUSTOM0_STATUS_FLAGS;
                if commit
                    || reg_write
                    || wb_wen
                    || wb_ren
                    || live_wen
                    || live_ren
                    || flags != baseline_flags
                {
                    return Err(format!(
                        "DIVERGENCE during no-flush fault drain at cycle {} (drain {}): commit={commit}, reg_write={reg_write}, wb_mem(wen={wb_wen},ren={wb_ren}), live_mem(wen={live_wen},ren={live_ren}), flags=0x{flags:03X} expected=0x{baseline_flags:03X}",
                        cycles,
                        drain_index + 1
                    ).into());
                }
                if !quiet {
                    println!(
                        "[fault-drain {}/{}] cycle {}: no commit, GPR write, memory access, or flag change",
                        drain_index + 1,
                        fault_drain_cycles,
                        cycles
                    );
                }
            }

            if let Some(target_pc) = fault_recovery_pc {
                if cycles >= cycle_budget {
                    return Err(
                        "INCOMPLETE: no cycle budget remains for fault redirect recovery".into(),
                    );
                }
                cycles += 1;
                unsafe { core.step(true, target_pc, false, true) };
                trace.push(cycle_trace(core, cycles));
                let redirected_pc = unsafe { core.get_pc() };
                let illegal_after_flush = unsafe { core.get_wb_illegal() };
                let flush_side_effect = unsafe {
                    core.get_wb_commit()
                        || core.get_wb_reg_write()
                        || core.get_wb_mem_wen()
                        || core.get_wb_mem_ren()
                        || core.get_mem_wen()
                        || core.get_mem_ren()
                        || (core.get_eflags() & CUSTOM0_STATUS_FLAGS) != baseline_flags
                };
                if redirected_pc != target_pc as u64 || illegal_after_flush || flush_side_effect {
                    return Err(format!(
                        "DIVERGENCE during fault redirect recovery at cycle {cycles}: fetch PC=0x{redirected_pc:08X} expected 0x{target_pc:08X}; wb_illegal={illegal_after_flush}; side_effect={flush_side_effect}"
                    ).into());
                }
                reference.cpu.pc = target_pc as u64;
                recovery_used = true;
                if !quiet {
                    println!(
                        "[fault-recovery] flush+redirect reached PC=0x{target_pc:08X}; illegal latch cleared; resuming lockstep"
                    );
                }
                matched_illegal = false;
                continue;
            }

            if fault_flush_only {
                if cycles >= cycle_budget {
                    return Err(
                        "INCOMPLETE: no cycle budget remains for standalone fault flush".into(),
                    );
                }
                let before_pc = unsafe { core.get_pc() };
                cycles += 1;
                unsafe { core.step(false, 0, false, true) };
                trace.push(cycle_trace(core, cycles));
                let after_pc = unsafe { core.get_pc() };
                let illegal_after_flush = unsafe { core.get_wb_illegal() };
                let flush_side_effect = unsafe {
                    core.get_wb_commit()
                        || core.get_wb_reg_write()
                        || core.get_wb_mem_wen()
                        || core.get_wb_mem_ren()
                        || core.get_mem_wen()
                        || core.get_mem_ren()
                        || (core.get_eflags() & CUSTOM0_STATUS_FLAGS) != baseline_flags
                };
                let expected_pc = before_pc.wrapping_add(4);
                if after_pc != expected_pc || illegal_after_flush || flush_side_effect {
                    return Err(format!(
                        "DIVERGENCE during standalone fault flush at cycle {cycles}: fetch PC=0x{after_pc:08X} expected normal sequential 0x{expected_pc:08X}; wb_illegal={illegal_after_flush}; side_effect={flush_side_effect}"
                    ).into());
                }
                if !quiet {
                    println!(
                        "[fault-flush] fetch PC advanced sequentially to 0x{after_pc:08X}; illegal latch cleared"
                    );
                }
            }
            finished = true;
            break;
        }

        if unsafe { core.get_wb_commit() } {
            let rtl_pc = unsafe { core.get_wb_pc() };
            let rtl_inst = unsafe { core.get_inst() };
            let rtl_rd = unsafe { core.get_wb_rd() } as usize;
            let rtl_value = unsafe { core.get_wb_result() };
            let rtl_reg_write = unsafe { core.get_wb_reg_write() };
            let expected_pc = reference.cpu.pc;
            let expected_inst = reference
                .memory
                .read_u32(expected_pc)
                .map_err(|e| {
                    format!(
                        "reference fetch failed at RTL cycle {cycle}, expected retirement {}, PC 0x{expected_pc:016X}: {e}",
                        retirements + 1
                    )
                })?;
            let retirement = retirements + 1;

            if rtl_pc != expected_pc {
                return Err(format!(
                    "{}",
                    divergence_report(
                        cycle,
                        retirement,
                        "retirement PC",
                        format!("0x{expected_pc:016X}"),
                        format!("0x{rtl_pc:016X}"),
                        expected_pc,
                        expected_inst,
                        None,
                        None,
                        rtl_pc,
                        rtl_inst,
                        rtl_reg_write,
                        rtl_rd,
                        rtl_value,
                        "Check reset/boot PC, branch redirect and flush behavior, and that the WB packet carries the retiring instruction's PC.",
                        last_matching_retirement.as_deref(),
                    )
                )
                .into());
            }
            if rtl_inst != expected_inst {
                return Err(divergence_report(
                    cycle,
                    retirement,
                    "retiring instruction",
                    format!("0x{expected_inst:08X}"),
                    format!("0x{rtl_inst:08X}"),
                    expected_pc,
                    expected_inst,
                    None,
                    None,
                    rtl_pc,
                    rtl_inst,
                    rtl_reg_write,
                    rtl_rd,
                    rtl_value,
                    "Check preload address/data, instruction-memory depth and indexing, and PC/instruction propagation through the pipeline.",
                    last_matching_retirement.as_deref(),
                ));
            }

            let expected_mem = expected_memory_event(expected_inst, &reference.cpu);
            let rtl_mem_wen = unsafe { core.get_wb_mem_wen() };
            let rtl_mem_ren = unsafe { core.get_wb_mem_ren() };
            let rtl_mem_addr = unsafe { core.get_wb_mem_addr() };
            let rtl_mem_wdata = unsafe { core.get_wb_mem_wdata() };
            let rtl_mem_mask = unsafe { core.get_wb_mem_wr_mask() };
            let expected_mem_wen = expected_mem.is_some_and(|event| event.write);
            let expected_mem_ren = expected_mem.is_some_and(|event| event.read);
            let expected_mem_desc = expected_mem
                .map(|event| event.describe())
                .unwrap_or_else(|| "no memory access".into());
            let rtl_mem_desc = if rtl_mem_wen || rtl_mem_ren {
                format!(
                    "read={} write={} addr=0x{rtl_mem_addr:016X} mask=0x{rtl_mem_mask:02X} wdata=0x{rtl_mem_wdata:016X}",
                    rtl_mem_ren, rtl_mem_wen
                )
            } else {
                "no memory access".into()
            };
            let mem_mismatch = rtl_mem_wen != expected_mem_wen
                || rtl_mem_ren != expected_mem_ren
                || expected_mem.is_some_and(|event| {
                    rtl_mem_addr != event.address
                        || rtl_mem_mask != event.mask
                        || (event.write && rtl_mem_wdata != event.write_data)
                });
            if mem_mismatch {
                return Err(format!(
                    "DIVERGENCE at RTL cycle {cycle}, retirement {retirement}\n\
                     Field: retirement memory event\n\
                     Expected: {expected_mem_desc}\n\
                     RTL:      {rtl_mem_desc}\n\
                     Record: PC=0x{rtl_pc:016X} inst=0x{rtl_inst:08X}\n\
                     Previous matching retirement: {}\n\
                     Check that MEM-to-WB metadata belongs to this valid instruction, and verify effective address, lane mask/data shifting, and killed-store handling.",
                    last_matching_retirement.as_deref().unwrap_or("none")
                ).into());
            }

            let is_exit_store = is_exit_store(expected_inst, &reference.cpu);
            let outcome = if is_exit_store {
                // The sentinel is a memory-mapped completion device outside
                // the reference RAM range. Validate its address, then retire
                // it as a successful store in the reference stream.
                reference.cpu.pc = reference.cpu.pc.wrapping_add(4);
                ExecutionResult::Ok
            } else {
                reference.step().map_err(|e| {
                    format!(
                        "reference execution failed at RTL cycle {cycle}, retirement {retirement} (PC 0x{expected_pc:016X}, instruction 0x{expected_inst:08X}): {e}"
                    )
                })?
            };
            if let ExecutionResult::Trap(reason) = &outcome {
                return Err(format!(
                    "reference trapped at RTL cycle {cycle}, retirement {retirement} (PC 0x{expected_pc:016X}, instruction 0x{expected_inst:08X}): {reason}"
                )
                .into());
            }

            let opcode = expected_inst & 0x7f;
            let writes_rd = matches!(
                opcode,
                0x03 | 0x13 | 0x17 | 0x1b | 0x33 | 0x37 | 0x3b | 0x67 | 0x6f | 0x73
            );
            let expected_rd = ((expected_inst >> 7) & 0x1f) as usize;
            let custom0 = opcode == 0x0b;
            let custom0_funct3 = (expected_inst >> 12) & 0x7;
            let expected_reg_write = if custom0 {
                matches!(custom0_funct3, 0b001 | 0b010) && expected_rd != 0
            } else {
                writes_rd && expected_rd != 0
            };
            let check_reg_write = custom0 || !matches!(opcode, 0x2b | 0x5b | 0x7b);
            if check_reg_write && rtl_reg_write != expected_reg_write {
                return Err(divergence_report(
                    cycle,
                    retirement,
                    "register-write enable",
                    expected_reg_write.to_string(),
                    rtl_reg_write.to_string(),
                    expected_pc,
                    expected_inst,
                    Some(expected_reg_write),
                    None,
                    rtl_pc,
                    rtl_inst,
                    rtl_reg_write,
                    rtl_rd,
                    rtl_value,
                    "Check opcode decode, destination/write-enable control, and whether the WB valid bit is aligned with this instruction.",
                    last_matching_retirement.as_deref(),
                ));
            }
            if expected_reg_write {
                if rtl_rd != expected_rd {
                    let expected_value = reference.cpu.read_reg(expected_rd);
                    return Err(divergence_report(
                        cycle,
                        retirement,
                        "destination register",
                        format!("x{expected_rd}"),
                        format!("x{rtl_rd}"),
                        expected_pc,
                        expected_inst,
                        Some(expected_reg_write),
                        Some(expected_value),
                        rtl_pc,
                        rtl_inst,
                        rtl_reg_write,
                        rtl_rd,
                        rtl_value,
                        "Check rd extraction, destination metadata propagation, and register-file write controls.",
                        last_matching_retirement.as_deref(),
                    ));
                }
                let expected_value = reference.cpu.read_reg(expected_rd);
                if rtl_value != expected_value {
                    return Err(divergence_report(
                        cycle,
                        retirement,
                        "writeback value",
                        format!("0x{expected_value:016X}"),
                        format!("0x{rtl_value:016X}"),
                        expected_pc,
                        expected_inst,
                        Some(expected_reg_write),
                        Some(expected_value),
                        rtl_pc,
                        rtl_inst,
                        rtl_reg_write,
                        rtl_rd,
                        rtl_value,
                        "Check instruction decode/ALU semantics, operand forwarding and stalls, XLEN masking, and the WB result path.",
                        last_matching_retirement.as_deref(),
                    ));
                }
            }

            if custom0 {
                let expected_flags = reference.cpu.arch_flags & CUSTOM0_STATUS_FLAGS;
                let rtl_flags = unsafe { core.get_eflags() } & CUSTOM0_STATUS_FLAGS;
                if rtl_flags != expected_flags {
                    return Err(divergence_report(
                        cycle,
                        retirement,
                        "custom-0 architectural flags",
                        format!("0x{expected_flags:016X}"),
                        format!("0x{rtl_flags:016X}"),
                        expected_pc,
                        expected_inst,
                        Some(expected_reg_write),
                        expected_reg_write.then(|| reference.cpu.read_reg(expected_rd)),
                        rtl_pc,
                        rtl_inst,
                        rtl_reg_write,
                        rtl_rd,
                        rtl_value,
                        "Check custom-0 flag width, update mask, carry/borrow, condition, and preserved-flag behavior.",
                        last_matching_retirement.as_deref(),
                    ));
                }
            }

            retirements += 1;
            observations.retirements += 1;
            let is_custom =
                matches!(opcode, 0x0b | 0x2b | 0x5b | 0x7b) || unsafe { core.get_custom_active() };
            if is_custom {
                custom_hits += 1;
            }
            if is_exit_store {
                exit_store_retired = true;
            }
            if !quiet && (retirements <= 10 || is_custom || is_exit_store) {
                let mem_suffix = expected_mem
                    .map(|event| format!(" memory=[{}]", event.describe()))
                    .unwrap_or_default();
                println!(
                    "[commit {retirements:>5}] PC=0x{rtl_pc:016X} inst=0x{rtl_inst:08X} rd=x{rtl_rd} write={} value=0x{rtl_value:016X}{}{mem_suffix}",
                    rtl_reg_write,
                    if is_custom { " custom" } else if is_exit_store { " exit" } else { "" }
                );
            }
            last_matching_retirement = Some(format!(
                "retirement {retirements}: PC=0x{rtl_pc:016X} inst=0x{rtl_inst:08X} write={} rd=x{rtl_rd} result=0x{rtl_value:016X}",
                rtl_reg_write
            ));
            if outcome == ExecutionResult::Halt {
                return Err(format!(
                    "reference halted at PC 0x{expected_pc:016X}, but the HDL completion contract requires a retired 0x{EXIT_ADDR:08X} sentinel store"
                )
                .into());
            }

            if retirement_limit == Some(retirements) {
                if !quiet {
                    println!("Bounded retirement target reached at cycle {cycle}.");
                }
                finished = true;
                break;
            }
        }

        if retirement_limit.is_none() && unsafe { core.get_wb_exit_done() } {
            if !exit_store_retired {
                return Err(format!(
                    "divergence at cycle {cycle}: HDL asserted WB exit-done before the reference stream retired the sentinel store; RTL WB PC=0x{:016X}, instruction=0x{:08X}, matching retirements={retirements}. Check sentinel address detection and MEM-to-WB exit tracking.",
                    unsafe { core.get_wb_pc() },
                    unsafe { core.get_inst() }
                ).into());
            }
            if !quiet {
                println!("WB exit sentinel retired at cycle {cycle}.");
            }
            finished = true;
            break;
        }
    }

    if !quiet {
        println!(
            "\nCycles: {}/{cycle_budget}; matching retirements: {retirements}; custom instructions: {custom_hits}",
            cycles
        );
    }
    if matched_illegal {
        if !quiet {
            println!("PASS: RTL illegal event matched the Gooney trap; requested fault containment checks passed.");
        }
        return Ok(());
    }
    if !finished {
        let expected_pc = reference.cpu.pc;
        let expected_next = reference.memory.read_u32(expected_pc).ok();
        let rtl_if_pc = unsafe { core.get_pc() };
        let completion = retirement_limit
            .map(|limit| format!("{limit} matching WB retirements"))
            .unwrap_or_else(|| "the WB exit sentinel".into());
        return Err(format!(
            "INCOMPLETE: {completion} was not reached within {cycle_budget} RTL cycles; matching retirements={retirements}; expected next retirement PC=0x{expected_pc:016X}{}; current RTL fetch PC=0x{rtl_if_pc:016X}; last matching RTL retirement={}. If zero instructions retired, check reset release, preload and WB-valid signaling. Increase the cycle budget only if the core is making progress; otherwise inspect commit signaling and the retirement trace.",
            expected_next.map(|insn| format!(", instruction=0x{insn:08X}")).unwrap_or_default(),
            last_matching_retirement.as_deref().unwrap_or("none")
        )
        .into());
    }
    if !quiet {
        match retirement_limit {
            Some(limit) => println!("PASS: all {limit} bounded WB retirements matched."),
            None => {
                println!("PASS: all compared WB retirements matched through the exit sentinel.")
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct LockstepObservations {
    pub(super) retirements: usize,
    pub(super) fetch_pc_hold_cycles: usize,
    pub(super) illegal_events: usize,
}

struct ArchitecturalSnapshot {
    reference_pc: u64,
    reference_flags: u64,
    reference_gprs: [u64; 32],
    rtl_pc: u64,
    rtl_flags: u64,
    rtl_gprs: [u64; 32],
}

impl ArchitecturalSnapshot {
    fn capture(core: &impl SimCore, reference: &VirtualMachine) -> Self {
        let mut reference_gprs = [0; 32];
        let mut rtl_gprs = [0; 32];
        for index in 0..32 {
            reference_gprs[index] = reference.cpu.read_reg(index);
            rtl_gprs[index] = unsafe { core.get_gpr(index as u8) };
        }

        Self {
            reference_pc: reference.cpu.pc,
            reference_flags: reference.cpu.arch_flags,
            reference_gprs,
            rtl_pc: unsafe { core.get_pc() },
            rtl_flags: unsafe { core.get_eflags() },
            rtl_gprs,
        }
    }

    fn render(&self) -> String {
        let mut output = format!(
            "Reference architectural state:\nPC=0x{:016X}\nFLAGS=0x{:016X}\n",
            self.reference_pc, self.reference_flags
        );
        for (index, value) in self.reference_gprs.iter().enumerate() {
            output.push_str(&format!("x{index:02}=0x{value:016X}\n"));
        }
        output.push_str(&format!(
            "\nRTL architectural state:\nPC=0x{:016X}\nFLAGS=0x{:016X}\n",
            self.rtl_pc, self.rtl_flags
        ));
        for (index, value) in self.rtl_gprs.iter().enumerate() {
            output.push_str(&format!("x{index:02}=0x{value:016X}\n"));
        }
        output
    }
}

fn cycle_trace(core: &impl SimCore, cycle: usize) -> String {
    unsafe {
        format!(
            "cycle={cycle} fetch_pc=0x{:08X} commit={} illegal={} wb_pc=0x{:016X} wb_insn=0x{:08X} rd=x{} reg_write={} result=0x{:016X} flags=0x{:016X} wb_mem(read={},write={},addr=0x{:016X},mask=0x{:02X},wdata=0x{:016X}) live_mem(read={},write={},addr=0x{:016X},wdata=0x{:016X})",
            core.get_pc(),
            core.get_wb_commit(),
            core.get_wb_illegal(),
            core.get_wb_pc(),
            core.get_inst(),
            core.get_wb_rd(),
            core.get_wb_reg_write(),
            core.get_wb_result(),
            core.get_eflags(),
            core.get_wb_mem_ren(),
            core.get_wb_mem_wen(),
            core.get_wb_mem_addr(),
            core.get_wb_mem_wr_mask(),
            core.get_wb_mem_wdata(),
            core.get_mem_ren(),
            core.get_mem_wen(),
            core.get_mem_addr(),
            core.get_mem_wdata(),
        )
    }
}

static ARTIFACT_SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn persist_failure_artifacts(
    artifact_root: &Path,
    divergence: &str,
    snapshot: &ArchitecturalSnapshot,
    trace: &[String],
    failing_image: Option<&[u8]>,
) -> Result<PathBuf, std::io::Error> {
    fs::create_dir_all(artifact_root)?;
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let path = loop {
        let sequence = ARTIFACT_SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let candidate = artifact_root.join(format!(
            "cosim-{timestamp}-{}-{sequence}",
            std::process::id()
        ));
        match fs::create_dir(&candidate) {
            Ok(()) => break candidate,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };

    fs::write(path.join("divergence.txt"), divergence)?;
    fs::write(path.join("snapshot.txt"), snapshot.render())?;
    if let Some(image) = failing_image {
        fs::write(path.join("failing.bin"), image)?;
    }
    let trace_text = if trace.is_empty() {
        String::new()
    } else {
        format!("{}\n", trace.join("\n"))
    };
    fs::write(path.join("trace.log"), trace_text)?;
    Ok(path)
}

#[derive(Clone, Copy)]
pub(super) struct ExpectedMemoryEvent {
    pub(super) read: bool,
    pub(super) write: bool,
    pub(super) address: u64,
    pub(super) write_data: u64,
    pub(super) mask: u8,
}

impl ExpectedMemoryEvent {
    pub(super) fn describe(self) -> String {
        format!(
            "read={} write={} addr=0x{:016X} mask=0x{:02X} wdata=0x{:016X}",
            self.read, self.write, self.address, self.mask, self.write_data
        )
    }
}

pub(super) fn expected_memory_event(
    insn: u32,
    cpu: &gooneymart_emu::cpu::CpuState,
) -> Option<ExpectedMemoryEvent> {
    let opcode = insn & 0x7f;
    let funct3 = (insn >> 12) & 0x7;
    let (read, write, bytes) = match (opcode, funct3) {
        (0x03, 0x0 | 0x4) | (0x23, 0x0) => (opcode == 0x03, opcode == 0x23, 1u32),
        (0x03, 0x1 | 0x5) | (0x23, 0x1) => (opcode == 0x03, opcode == 0x23, 2u32),
        (0x03, 0x2 | 0x6) | (0x23, 0x2) => (opcode == 0x03, opcode == 0x23, 4u32),
        (0x03, 0x3) | (0x23, 0x3) => (opcode == 0x03, opcode == 0x23, 8u32),
        _ => return None,
    };

    let rs1 = ((insn >> 15) & 0x1f) as usize;
    let immediate = if opcode == 0x03 {
        ((insn >> 20) & 0xfff) as i32
    } else {
        let raw = (((insn >> 25) & 0x7f) << 5) | ((insn >> 7) & 0x1f);
        raw as i32
    };
    let sign_extended_imm = ((immediate << 20) >> 20) as i64 as u64;
    let address = cpu.read_reg(rs1).wrapping_add(sign_extended_imm);
    let raw_write_data = if write {
        cpu.read_reg(((insn >> 20) & 0x1f) as usize)
    } else {
        0
    };
    let lane = (address & 0x7) as u32;
    let size_mask = ((1u16 << bytes) - 1) as u8;
    let mask = size_mask.wrapping_shl(lane);
    let write_data = raw_write_data.wrapping_shl(lane * 8);

    Some(ExpectedMemoryEvent {
        read,
        write,
        address,
        write_data,
        mask,
    })
}

#[allow(clippy::too_many_arguments)]
fn divergence_report(
    cycle: usize,
    retirement: usize,
    field: &str,
    expected: String,
    actual: String,
    expected_pc: u64,
    expected_inst: u32,
    expected_write: Option<bool>,
    expected_value: Option<u64>,
    rtl_pc: u64,
    rtl_inst: u32,
    rtl_write: bool,
    rtl_rd: usize,
    rtl_value: u64,
    hint: &str,
    previous: Option<&str>,
) -> Box<dyn Error> {
    format!(
        "DIVERGENCE at RTL cycle {cycle}, retirement {retirement}\n\
         Field: {field}\n\
         Expected: {expected}\n\
         RTL:      {actual}\n\
         Reference record: PC=0x{expected_pc:016X} inst=0x{expected_inst:08X} write={} rd=x{} result={}\n\
         RTL record:       PC=0x{rtl_pc:016X} inst=0x{rtl_inst:08X} write={rtl_write} rd=x{rtl_rd} result=0x{rtl_value:016X}\n\
         Likely checks: {hint}\n\
         Previous matching retirement: {}",
        expected_write.map(|v| v.to_string()).unwrap_or_else(|| "not checked".into()),
        ((expected_inst >> 7) & 0x1f),
        expected_value.map(|v| format!("0x{v:016X}")).unwrap_or_else(|| "not computed".into()),
        previous.unwrap_or("none"),
    )
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::SimCore;
    use std::sync::Mutex;

    static BRIDGE_TEST_LOCK: Mutex<()> = Mutex::new(());

    struct BridgeTestGuard;

    impl BridgeTestGuard {
        fn start(core: &ActiveSimCore, program: &[u32]) -> Self {
            unsafe {
                core.init("");
                for (index, insn) in program.iter().copied().enumerate() {
                    core.load_insn(RESET_PC + index as u32 * 4, insn);
                }
            }
            Self
        }
    }

    impl Drop for BridgeTestGuard {
        fn drop(&mut self) {
            unsafe {
                ActiveSimCore.destroy();
            }
        }
    }

    fn image_bytes(program: &[u32]) -> Vec<u8> {
        program.iter().flat_map(|insn| insn.to_le_bytes()).collect()
    }

    #[test]
    fn test_gpr_readback_matches_arch_state() {
        let _lock = BRIDGE_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let core = ActiveSimCore;
        let program = [0x02A0_0093, 0x0030_8113, 0x0011_01B3];
        let _guard = BridgeTestGuard::start(&core, &program);
        let mut reference = VirtualMachine::new_without_plugins(16 * 1024 * 1024);
        reference.load_program(&image_bytes(&program)).unwrap();

        let mut retirements = 0;
        for _ in 0..32 {
            unsafe {
                core.step(false, 0, false, false);
            }
            if unsafe { core.get_wb_commit() } {
                let outcome = reference.step().unwrap();
                assert_eq!(outcome, ExecutionResult::Ok);
                retirements += 1;
                if retirements == program.len() {
                    break;
                }
            }
        }

        assert_eq!(retirements, program.len());
        unsafe {
            core.tick();
        }
        for index in 0..32 {
            assert_eq!(
                unsafe { core.get_gpr(index as u8) },
                reference.cpu.read_reg(index),
                "GPR x{index} differs after the architectural writeback settles"
            );
        }
        assert_eq!(unsafe { core.get_gpr(0) }, 0);
        assert_eq!(unsafe { core.get_gpr(1) }, 42);
        assert_eq!(unsafe { core.get_gpr(2) }, 45);
        assert_eq!(unsafe { core.get_gpr(3) }, 87);
    }

    #[test]
    fn test_fault_and_reset_gpr_snapshot() {
        let _lock = BRIDGE_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let core = ActiveSimCore;
        let program = [0x0550_0293, 0x7000_800B, 0x0660_0313];
        let _guard = BridgeTestGuard::start(&core, &program);
        let mut reference = VirtualMachine::new_without_plugins(16 * 1024 * 1024);
        reference.load_program(&image_bytes(&program)).unwrap();

        let mut fault_snapshot = None;
        for _ in 0..32 {
            unsafe {
                core.step(false, 0, false, false);
            }
            if unsafe { core.get_wb_commit() } {
                assert_eq!(reference.step().unwrap(), ExecutionResult::Ok);
            }
            if unsafe { core.get_wb_illegal() } {
                assert!(matches!(
                    reference.step().unwrap(),
                    ExecutionResult::Trap(_)
                ));
                fault_snapshot = Some(ArchitecturalSnapshot::capture(&core, &reference));
                break;
            }
        }

        let fault_snapshot = fault_snapshot.expect("RTL should report the malformed custom-0 op");
        assert_eq!(fault_snapshot.reference_gprs[5], 0x55);
        assert_eq!(fault_snapshot.rtl_gprs[5], 0x55);
        assert_eq!(fault_snapshot.reference_gprs[6], 0);
        assert_eq!(fault_snapshot.rtl_gprs[6], 0);
        let fault_text = fault_snapshot.render();
        assert!(fault_text.contains("x05=0x0000000000000055"));
        assert!(fault_text.contains("x06=0x0000000000000000"));

        unsafe {
            core.set_reset(true);
            core.tick();
            core.tick();
        }
        let reset_reference = VirtualMachine::new_without_plugins(16 * 1024 * 1024);
        let reset_snapshot = ArchitecturalSnapshot::capture(&core, &reset_reference);
        assert_eq!(reset_snapshot.rtl_pc, RESET_PC as u64);
        assert!(reset_snapshot.rtl_gprs.iter().all(|value| *value == 0));
        assert!(reset_snapshot.render().contains("x05=0x0000000000000000"));
    }

    struct MismatchingCore {
        gprs: [u64; 32],
    }

    impl SimCore for MismatchingCore {
        unsafe fn init(&self, _: &str) {}
        unsafe fn destroy(&self) {}
        unsafe fn set_reset(&self, _: bool) {}
        unsafe fn tick(&self) {}
        unsafe fn load_insn(&self, _: u32, _: u32) {}
        unsafe fn step(&self, _: bool, _: u32, _: bool, _: bool) {}
        unsafe fn get_pc(&self) -> u64 {
            (RESET_PC + 8) as u64
        }
        unsafe fn get_gpr(&self, reg_idx: u8) -> u64 {
            self.gprs[reg_idx as usize & 31]
        }
        unsafe fn get_wb_pc(&self) -> u64 {
            (RESET_PC + 4) as u64
        }
        unsafe fn get_wb_result(&self) -> u64 {
            0
        }
        unsafe fn get_wb_rd(&self) -> u8 {
            0
        }
        unsafe fn get_wb_commit(&self) -> bool {
            true
        }
        unsafe fn get_wb_illegal(&self) -> bool {
            false
        }
        unsafe fn get_wb_reg_write(&self) -> bool {
            false
        }
        unsafe fn get_wb_mem_wen(&self) -> bool {
            false
        }
        unsafe fn get_wb_mem_ren(&self) -> bool {
            false
        }
        unsafe fn get_wb_mem_addr(&self) -> u64 {
            0
        }
        unsafe fn get_wb_mem_wdata(&self) -> u64 {
            0
        }
        unsafe fn get_wb_mem_wr_mask(&self) -> u8 {
            0
        }
        unsafe fn get_wb_exit_done(&self) -> bool {
            false
        }
        unsafe fn get_eflags(&self) -> u64 {
            0
        }
        unsafe fn get_mem_ren(&self) -> bool {
            false
        }
        unsafe fn get_mem_wen(&self) -> bool {
            false
        }
        unsafe fn get_mem_addr(&self) -> u64 {
            0
        }
        unsafe fn get_mem_wdata(&self) -> u64 {
            0
        }
        unsafe fn get_mem_rdata(&self) -> u64 {
            0
        }
        unsafe fn get_inst(&self) -> u32 {
            0x13
        }
        unsafe fn get_custom_active(&self) -> bool {
            false
        }
        unsafe fn get_sim_done(&self) -> bool {
            false
        }
    }

    fn unique_temp_dir(label: &str) -> PathBuf {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "gooney-cosim-{label}-{}-{timestamp}",
            std::process::id()
        ))
    }

    #[test]
    fn test_mismatch_snapshot_and_trace_artifacts() {
        let artifact_root = unique_temp_dir("artifacts");
        let mut reference = VirtualMachine::new_without_plugins(16 * 1024 * 1024);
        let firmware = image_bytes(&[0x0000_0013]);
        reference.load_program(&firmware).unwrap();
        let mut gprs = [0; 32];
        gprs[5] = 0xDEAD_BEEF;
        let core = MismatchingCore { gprs };
        let mut observations = LockstepObservations::default();

        let error = run_lockstep_with_artifact_root(
            &core,
            &mut reference,
            1,
            None,
            0,
            false,
            None,
            &firmware,
            true,
            &artifact_root,
            &mut observations,
        )
        .unwrap_err()
        .to_string();

        assert!(error.contains("DIVERGENCE at RTL cycle 1"));
        let artifact_dir = fs::read_dir(&artifact_root)
            .unwrap()
            .next()
            .expect("failure artifact directory")
            .unwrap()
            .path();
        let divergence = fs::read_to_string(artifact_dir.join("divergence.txt")).unwrap();
        let snapshot = fs::read_to_string(artifact_dir.join("snapshot.txt")).unwrap();
        let trace = fs::read_to_string(artifact_dir.join("trace.log")).unwrap();
        let failing_image = fs::read(artifact_dir.join("failing.bin")).unwrap();
        assert!(divergence.contains("retirement PC"));
        assert!(snapshot.contains("x05=0x00000000DEADBEEF"));
        assert!(trace.contains("cycle=1"));
        assert_eq!(failing_image, firmware);
        assert!(error.contains(&artifact_dir.display().to_string()));

        fs::remove_dir_all(artifact_root).unwrap();
    }
}
