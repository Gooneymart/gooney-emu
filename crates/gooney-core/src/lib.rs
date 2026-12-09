//! Functional, single-hart RV64I interpreter for raw 32-bit instructions.
//!
//! The execution environment has no compressed (`C`) or privileged ISA state.
//! `ECALL` is intercepted by the decoder as the runner's halt convention,
//! unimplemented CSR/privileged instructions trap, and data misalignment is
//! handled by the byte-addressable memory model.

pub mod cpu;
pub mod decoder;
pub mod logger;
pub mod memory;
pub mod vm;
