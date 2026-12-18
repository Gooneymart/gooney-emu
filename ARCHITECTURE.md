# Gooney Architecture: A Guide for Learning RISC-V

Gooney is a small Rust instruction-set simulator intended for studying how encoded RISC-V instructions change CPU state. This document follows one instruction from fetch through execution and points to the code that implements each part.

Gooney is a **functional interpreter**, not a cycle-accurate CPU model. It executes one instruction at a time in software. The `gooney-tui` crate is currently a command-line front end with a simple shell; it is not a full-screen terminal UI.

## What Gooney models

The core models a single hart with 64-bit integer registers and a 64-bit program counter. It accepts flat, little-endian binaries containing 32-bit instructions, starts them at the project-defined address `0x80000000`, and uses a byte-addressed memory vector.

The start address is a Gooney execution-environment convention; the RISC-V ISA does not require processors to boot at this address. The core does not load ELF files or implement the compressed (`C`) extension.

## Follow one instruction

The main execution path is:

```text
VirtualMachine::step
       │
       ├─ check 4-byte instruction alignment
       ├─ fetch a 32-bit word from Memory at CPU.pc
       └─ Decoder::decode_and_execute
                    │
                    ├─ choose an instruction family from opcode
                    ├─ extract rd, rs1, rs2, funct3, funct7
                    └─ execute the instruction and update CPU state
```

Start with these files:

- [vm.rs](crates/gooney-core/src/vm.rs) — fetches and executes one instruction; runs until ECALL, a trap, or the instruction limit.
- [decoder/mod.rs](crates/gooney-core/src/decoder/mod.rs) — dispatches on the seven-bit opcode and extracts common fields.
- [cpu.rs](crates/gooney-core/src/cpu.rs) — holds integer registers, PC, custom-0 status flags, and extension handler slots.
- [memory.rs](crates/gooney-core/src/memory.rs) — provides little-endian reads and writes over the configured byte range.

For most successful instructions, the handler updates the destination register and advances `pc` by four. Branches and jumps instead set `pc` to their computed target. A trap leaves the current instruction's PC in place so the caller can report where execution stopped.

## Reading an instruction word

Base RISC-V instructions are 32-bit words. The major opcode is in bits `[6:0]`; register fields and function fields identify the operation. The I, R, S, B, U, and J formats place or split immediates differently. In particular, B- and J-format immediate bits are rearranged in the instruction and then sign-extended before being added to the PC. The [RISC-V unprivileged ISA manual](https://docs.riscv.org/reference/isa/unpriv/intro.html) describes the formats, and the [RV64I chapter](https://docs.riscv.org/reference/isa/unpriv/rv64.html) defines the 64-bit integer operations.

For example, `0x00A00093` encodes `addi x1, x0, 10`. The decoder routes its `OP-IMM` opcode to the immediate arithmetic handler; that handler sign-extends the immediate, reads `x0` as zero, writes `10` to `x1`, and advances the PC.

The base instruction formats can be read as follows (fields are shown from the most-significant instruction bit to the least-significant bit):

| Format | Fields |
|---|---|
| R | `funct7 @ [31:25] · rs2 @ [24:20] · rs1 @ [19:15] · funct3 @ [14:12] · rd @ [11:7] · opcode @ [6:0]` |
| I | `imm[11:0] @ [31:20] · rs1 @ [19:15] · funct3 @ [14:12] · rd @ [11:7] · opcode @ [6:0]` |
| S | `imm[11:5] @ [31:25] · rs2 @ [24:20] · rs1 @ [19:15] · funct3 @ [14:12] · imm[4:0] @ [11:7] · opcode @ [6:0]` |
| B | `imm[12] @ [31] · imm[10:5] @ [30:25] · rs2 @ [24:20] · rs1 @ [19:15] · funct3 @ [14:12] · imm[4:1] @ [11:8] · imm[11] @ [7] · opcode @ [6:0]` |
| U | `imm[31:12] @ [31:12] · rd @ [11:7] · opcode @ [6:0]` |
| J | `imm[20] @ [31] · imm[10:1] @ [30:21] · imm[11] @ [20] · imm[19:12] @ [19:12] · rd @ [11:7] · opcode @ [6:0]` |

The B and J immediate fields are intentionally split across the instruction word. Their low bit is implicit zero; the remaining bits are reassembled and sign-extended by the decoder. RV64 shift-immediate instructions use six shift-amount bits, while `*W` word shifts use five. [The official RV64I specification](https://docs.riscv.org/reference/isa/unpriv/rv64.html) describes these rules in full.

## Instruction families in the source

| RISC-V operation family | Source | What to look for |
|---|---|---|
| Immediate arithmetic and logic (`ADDI`, `SLTI`, `XORI`, shifts, and RV64 word-immediate operations) | [arithmetic/imm.rs](crates/gooney-core/src/decoder/arithmetic/imm.rs) | Immediate extraction, signed comparisons, six-bit RV64 shift amounts, and sign extension of 32-bit results |
| Register arithmetic and logic (`ADD`, `SUB`, shifts, comparisons, and `*W` operations) | [arithmetic/reg.rs](crates/gooney-core/src/decoder/arithmetic/reg.rs) | `funct3`/`funct7` selection, wrapping arithmetic, and word-result sign extension |
| Upper immediates (`LUI`, `AUIPC`) | [arithmetic/upper.rs](crates/gooney-core/src/decoder/arithmetic/upper.rs) | Building a signed upper immediate and adding it to the current PC |
| Conditional branches, `JAL`, and `JALR` | [control.rs](crates/gooney-core/src/decoder/control.rs) | B/J immediate reconstruction, signed versus unsigned comparisons, link values, and aligned targets |
| Loads and stores (`LB`–`LWU`, `SB`–`SD`) | [memory_instr.rs](crates/gooney-core/src/decoder/memory_instr.rs) | Effective-address calculation, access width, sign/zero extension, and PC updates |
| Project custom-0 (`UPDFLAG`, `EVALCOND`, `SUBREG`) | [custom0.rs](crates/gooney-core/src/decoder/custom0.rs) | Width/sub-op decoding, x86-style status flags, condition evaluation, and lane extraction |
| `FENCE`, `FENCE.I`, system instructions, and unsupported CSR operations | [system.rs](crates/gooney-core/src/decoder/system.rs) | Encoding checks and the boundary between implemented and unsupported system behavior |

`Decoder::decode_and_execute` returns `ExecutionResult::Ok`, `Halt`, or `Trap`. Unsupported encodings are reported as traps rather than silently treated as no-ops.

## CPU state and memory model

`CpuState` contains 32 integer registers (`x0`–`x31`), `pc`, and the custom-0 status flags. Register accesses through `read_reg` and `write_reg` preserve the architectural `x0 = 0` rule. The flag bits use `CF/PF/AF/ZF/SF/OF` at positions `0/2/4/6/7/11`; custom-0 operations update or preserve them as specified by the contract.

`Memory` is a contiguous byte array mapped from a configured base address. Multi-byte reads and writes use little-endian byte order. This execution environment permits misaligned data accesses by combining bytes; instruction fetch still requires 4-byte alignment because the `C` extension is not implemented. Accesses outside the allocated memory range fail.

The current HDL datapath has a narrower integration contract: each load/store must fit inside one aligned 64-bit data beat, `(effective_address & 7) + width_bytes <= 8`. Gooney's software semantics are unchanged and continue to combine bytes across beat boundaries. At a mixed software/HDL execution boundary, accesses outside the HDL subset must be dispatched to the Gooney software/JIT fallback; the current `cosim` runner does not implement dynamic fallback.

The VM maps program bytes at `0x80000000`. The default memory size depends on the caller: the TUI workload runner currently creates a 16 MiB memory region, while tests may choose smaller regions.

## Running and exploring the core

Run one of the hand-encoded workload binaries:

```bash
cargo run -p gooney-tui -- run workloads/imm_logic_test.bin
```

The workload runner prints the final register state when the program reaches its ECALL stop convention. The workload files are useful examples of raw instruction words, but they do not by themselves assert expected results.

Run the core unit and integration tests:

```bash
cargo test -p gooney-core
```

The root-level integration suite is [tests/gooney_core_execution.rs](tests/gooney_core_execution.rs). It exercises real decoder paths for immediate comparisons, RV64 shifts, backward control flow, memory operations, traps, and VM stop/timeout behavior. See [tests/README.md](tests/README.md) for the distinction between software-core tests and HDL co-simulation images.

A productive learning loop is:

1. Pick one instruction and identify its format in the ISA manual.
2. Find its opcode dispatch in [decoder/mod.rs](crates/gooney-core/src/decoder/mod.rs).
3. Follow the handler and write down how it extracts operands, computes the result, and changes `pc` or memory.
4. Find or add an encoded-instruction integration case and assert the resulting state.
5. Compare edge cases: negative immediates, signed versus unsigned values, x0 destinations, and boundary shift amounts.

## Execution-environment choices and limits

These details are useful when interpreting results:

- Exact `ECALL` (`0x00000073`) is treated by the decoder as the runner's **halt convention**. This is a host-runner behavior, not privileged trap entry.
- `EBREAK` produces a trap result. The core does not model privileged trap vectors, privilege modes, page tables, or a CSR file.
- CSR instructions are unsupported and trap. The old “minimal Zicsr” description does not reflect the current implementation.
- `FENCE` is a no-op in this single-hart, sequential memory model. `FENCE.I` is also a no-op because instruction fetch reads the current memory contents directly and there is no instruction cache.
- The core implements the RV64I integer instruction families listed above, but not `C`, `M`, `A`, floating-point, vector, or privileged extensions.
- Custom opcodes are outside standard RV64I. Custom-0 has a built-in project-defined oracle; a connected slot-0 plugin overrides it for interactive experiments. Other custom slots require a connected handler or trap.

These constraints mean Gooney is best used to learn and validate the implemented functional subset. It is not a complete privileged-system emulator or a timing model.

## Co-simulation status

Gooney also contains a Verilator bridge and a `cosim` command for comparing RTL writeback records with the software model. A meaningful raw-RV64I comparison requires the RTL to fetch and execute the same loaded instruction words and expose retirement-aligned PC, instruction, register, and memory effects. The current HDL prototype is still being brought to that contract; see [hdl/COSIM.md](hdl/COSIM.md) for its status and prerequisites.
