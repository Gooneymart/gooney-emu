// crates/gooney-tui/src/bridge.rs
use std::os::raw::{c_char, c_int};
#[allow(dead_code)]
mod ffi {
    use super::*;
    extern "C" {
        pub fn gooney_sim_init(config: *const c_char);
        pub fn gooney_sim_destroy();
        pub fn gooney_sim_set_reset(reset_asserted: c_int);
        pub fn gooney_sim_tick();
        pub fn gooney_sim_step(branch_taken: c_int, target_pc: u32, stall: c_int, flush: c_int);
        pub fn gooney_sim_load_insn(addr: u32, insn: u32);

        pub fn gooney_sim_get_pc() -> u32;
        pub fn gooney_sim_get_gpr(reg_idx: u8) -> u64;
        pub fn gooney_sim_get_wb_pc() -> u32;
        pub fn gooney_sim_get_wb_insn() -> u32;
        pub fn gooney_sim_get_wb_result() -> u64;
        pub fn gooney_sim_get_wb_rd() -> u8;
        pub fn gooney_sim_get_wb_commit() -> c_int;
        pub fn gooney_sim_get_wb_illegal() -> c_int;
        pub fn gooney_sim_get_wb_reg_write() -> c_int;
        pub fn gooney_sim_get_wb_mem_wen() -> c_int;
        pub fn gooney_sim_get_wb_mem_ren() -> c_int;
        pub fn gooney_sim_get_wb_mem_addr() -> u64;
        pub fn gooney_sim_get_wb_mem_wdata() -> u64;
        pub fn gooney_sim_get_wb_mem_wr_mask() -> u8;
        pub fn gooney_sim_get_wb_exit_done() -> c_int;
        pub fn gooney_sim_get_flags() -> u64;

        pub fn gooney_sim_get_mem_ren() -> c_int;
        pub fn gooney_sim_get_mem_wen() -> c_int;
        pub fn gooney_sim_get_mem_addr() -> u64;
        pub fn gooney_sim_get_mem_wdata() -> u64;
        pub fn gooney_sim_get_mem_rdata() -> u64;
        pub fn gooney_sim_get_extension_active() -> c_int;
        pub fn gooney_sim_get_sim_done() -> c_int;
    }
}
#[allow(dead_code)]
pub trait SimCore {
    unsafe fn init(&self, firmware_path: &str);
    unsafe fn destroy(&self);
    unsafe fn set_reset(&self, reset_asserted: bool);
    unsafe fn tick(&self);
    unsafe fn load_insn(&self, addr: u32, insn: u32);
    unsafe fn step(&self, branch_taken: bool, target_pc: u32, stall: bool, flush: bool);
    unsafe fn get_pc(&self) -> u64;
    unsafe fn get_gpr(&self, reg_idx: u8) -> u64;
    unsafe fn get_wb_pc(&self) -> u64;
    unsafe fn get_wb_result(&self) -> u64;
    unsafe fn get_wb_rd(&self) -> u8;
    unsafe fn get_wb_commit(&self) -> bool;
    unsafe fn get_wb_illegal(&self) -> bool;
    unsafe fn get_wb_reg_write(&self) -> bool;
    unsafe fn get_wb_mem_wen(&self) -> bool;
    unsafe fn get_wb_mem_ren(&self) -> bool;
    unsafe fn get_wb_mem_addr(&self) -> u64;
    unsafe fn get_wb_mem_wdata(&self) -> u64;
    unsafe fn get_wb_mem_wr_mask(&self) -> u8;
    unsafe fn get_wb_exit_done(&self) -> bool;
    unsafe fn get_eflags(&self) -> u64;
    unsafe fn get_mem_ren(&self) -> bool;
    unsafe fn get_mem_wen(&self) -> bool;
    unsafe fn get_mem_addr(&self) -> u64;
    unsafe fn get_mem_wdata(&self) -> u64;
    unsafe fn get_mem_rdata(&self) -> u64;
    unsafe fn get_inst(&self) -> u32;
    unsafe fn get_custom_active(&self) -> bool;
    unsafe fn get_sim_done(&self) -> bool;
}

pub struct ActiveSimCore;

impl SimCore for ActiveSimCore {
    unsafe fn init(&self, firmware_path: &str) {
        let _ = firmware_path; // Firmware is loaded through gooney_sim_load_insn after init.
        ffi::gooney_sim_init(std::ptr::null::<c_char>());
    }
    unsafe fn destroy(&self) {
        ffi::gooney_sim_destroy();
    }
    unsafe fn set_reset(&self, reset_asserted: bool) {
        ffi::gooney_sim_set_reset(reset_asserted as c_int);
    }
    unsafe fn tick(&self) {
        ffi::gooney_sim_tick();
    }
    unsafe fn load_insn(&self, addr: u32, insn: u32) {
        ffi::gooney_sim_load_insn(addr, insn);
    }
    unsafe fn step(&self, branch_taken: bool, target_pc: u32, stall: bool, flush: bool) {
        ffi::gooney_sim_step(
            branch_taken as c_int,
            target_pc,
            stall as c_int,
            flush as c_int,
        );
    }
    unsafe fn get_pc(&self) -> u64 {
        ffi::gooney_sim_get_pc() as u64
    }
    unsafe fn get_gpr(&self, reg_idx: u8) -> u64 {
        ffi::gooney_sim_get_gpr(reg_idx)
    }
    unsafe fn get_wb_pc(&self) -> u64 {
        ffi::gooney_sim_get_wb_pc() as u64
    }
    unsafe fn get_wb_result(&self) -> u64 {
        ffi::gooney_sim_get_wb_result()
    }
    unsafe fn get_wb_rd(&self) -> u8 {
        ffi::gooney_sim_get_wb_rd()
    }
    unsafe fn get_wb_commit(&self) -> bool {
        ffi::gooney_sim_get_wb_commit() != 0
    }
    unsafe fn get_wb_illegal(&self) -> bool {
        ffi::gooney_sim_get_wb_illegal() != 0
    }
    unsafe fn get_wb_reg_write(&self) -> bool {
        ffi::gooney_sim_get_wb_reg_write() != 0
    }
    unsafe fn get_wb_mem_wen(&self) -> bool {
        ffi::gooney_sim_get_wb_mem_wen() != 0
    }
    unsafe fn get_wb_mem_ren(&self) -> bool {
        ffi::gooney_sim_get_wb_mem_ren() != 0
    }
    unsafe fn get_wb_mem_addr(&self) -> u64 {
        ffi::gooney_sim_get_wb_mem_addr()
    }
    unsafe fn get_wb_mem_wdata(&self) -> u64 {
        ffi::gooney_sim_get_wb_mem_wdata()
    }
    unsafe fn get_wb_mem_wr_mask(&self) -> u8 {
        ffi::gooney_sim_get_wb_mem_wr_mask()
    }
    unsafe fn get_wb_exit_done(&self) -> bool {
        ffi::gooney_sim_get_wb_exit_done() != 0
    }
    unsafe fn get_eflags(&self) -> u64 {
        ffi::gooney_sim_get_flags()
    }
    unsafe fn get_mem_ren(&self) -> bool {
        ffi::gooney_sim_get_mem_ren() != 0
    }
    unsafe fn get_mem_wen(&self) -> bool {
        ffi::gooney_sim_get_mem_wen() != 0
    }
    unsafe fn get_mem_addr(&self) -> u64 {
        ffi::gooney_sim_get_mem_addr()
    }
    unsafe fn get_mem_wdata(&self) -> u64 {
        ffi::gooney_sim_get_mem_wdata()
    }
    unsafe fn get_mem_rdata(&self) -> u64 {
        ffi::gooney_sim_get_mem_rdata()
    }
    unsafe fn get_inst(&self) -> u32 {
        ffi::gooney_sim_get_wb_insn()
    }
    unsafe fn get_custom_active(&self) -> bool {
        ffi::gooney_sim_get_extension_active() != 0
    }
    unsafe fn get_sim_done(&self) -> bool {
        ffi::gooney_sim_get_sim_done() != 0
    }
}
