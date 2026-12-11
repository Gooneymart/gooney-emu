use crate::bridge::{ActiveSimCore, SimCore};
use crate::commands::firmware::{is_exit_store, read_raw_image, EXIT_ADDR, RESET_PC};
use gooneymart_emu::decoder::ExecutionResult;
use gooneymart_emu::vm::VirtualMachine;
use std::error::Error;

pub fn execute(
    firmware_path: &str,
    cycle_budget: usize,
    retirement_limit: Option<usize>,
) -> Result<(), Box<dyn Error>> {
    if cycle_budget == 0 {
        return Err("simulation cycle budget must be greater than zero".into());
    }
    if retirement_limit == Some(0) {
        return Err("retirement limit must be greater than zero".into());
    }
    let firmware = read_raw_image(firmware_path)?;

    let mut reference = VirtualMachine::new(16 * 1024 * 1024);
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
    println!("Checks: WB PC, instruction, register write, destination, result, and memory events");
    match retirement_limit {
        Some(limit) => println!("Completion: {limit} matching WB retirements"),
        None => println!("Completion: retired WB exit sentinel"),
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

    let result = run_lockstep(&core, &mut reference, cycle_budget, retirement_limit);
    unsafe {
        core.destroy();
    }
    result
}

fn run_lockstep(
    core: &impl SimCore,
    reference: &mut VirtualMachine,
    cycle_budget: usize,
    retirement_limit: Option<usize>,
) -> Result<(), Box<dyn Error>> {
    let mut retirements = 0usize;
    let mut custom_hits = 0usize;
    let mut exit_store_retired = false;
    let mut finished = false;
    let mut cycles = 0usize;
    let mut last_matching_retirement: Option<String> = None;

    for cycle in 1..=cycle_budget {
        cycles = cycle;
        unsafe {
            core.step(false, 0, false, false);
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
            let expected_reg_write = writes_rd && expected_rd != 0;
            if !matches!(opcode, 0x0b | 0x2b | 0x5b | 0x7b) && rtl_reg_write != expected_reg_write {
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

            retirements += 1;
            let is_custom =
                matches!(opcode, 0x0b | 0x2b | 0x5b | 0x7b) || unsafe { core.get_custom_active() };
            if is_custom {
                custom_hits += 1;
            }
            if is_exit_store {
                exit_store_retired = true;
            }
            if retirements <= 10 || is_custom || is_exit_store {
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
                println!("Bounded retirement target reached at cycle {cycle}.");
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
            println!("WB exit sentinel retired at cycle {cycle}.");
            finished = true;
            break;
        }
    }

    println!(
        "\nCycles: {}/{cycle_budget}; matching retirements: {retirements}; custom instructions: {custom_hits}",
        cycles
    );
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
    match retirement_limit {
        Some(limit) => println!("PASS: all {limit} bounded WB retirements matched."),
        None => println!("PASS: all compared WB retirements matched through the exit sentinel."),
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct ExpectedMemoryEvent {
    read: bool,
    write: bool,
    address: u64,
    write_data: u64,
    mask: u8,
}

impl ExpectedMemoryEvent {
    fn describe(self) -> String {
        format!(
            "read={} write={} addr=0x{:016X} mask=0x{:02X} wdata=0x{:016X}",
            self.read, self.write, self.address, self.mask, self.write_data
        )
    }
}

fn expected_memory_event(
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
