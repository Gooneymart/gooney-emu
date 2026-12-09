# Gooney Co-Simulation: Oracle Validation and Pre-Synthesis Risk Reduction

## Mission

Use **Gooney-emu as the architectural software oracle** for the Gooney HDL prototype. Run the same RV64I instruction image through both implementations, compare their architectural results at instruction retirement, and catch functional and pipeline defects before the first FPGA synthesis.

The goal is to make the HDL an instruction-executing RV64I prototype and make Gooney a repeatable validation tool for it. Co-simulation can provide useful evidence for a TRL4 laboratory prototype, but a passing software/RTL comparison by itself does not assign a TRL or replace the project's broader validation evidence.

## Validation model

The HDL and software model need to start from the same program and architectural state. The HDL may take multiple clocks to retire an instruction; Gooney executes an instruction functionally in one step. Compare **one retirement record at a time**, rather than requiring both implementations to advance on the same clock.

```text
                       same firmware and initial state
                         ┌────────┴────────┐
                         ▼                 ▼
                Gooney RV64I model     Verilated HDL core
                functional step        pipeline / clocks
                         │                 │
                         └──── retirement records ────┘
                                      │
                                      ▼
                          first mismatch or pass
```

At each valid `wb_commit`, the HDL should provide a retirement record that identifies the instruction and all architectural effects of that instruction. Pipeline bubbles do not retire and must not be compared as instructions.

### Retirement comparison contract

| Field | Required interpretation |
|---|---|
| `wb_commit` | A valid architectural instruction retired; low means no retirement |
| `wb_pc` | Address of the instruction retiring now |
| `wb_insn` | The raw instruction word corresponding to `wb_pc` and this retirement |
| `wb_reg_write`, `wb_rd`, `wb_result` | Register writeback for this instruction; `x0` is never architecturally changed |
| Memory retirement data | Read/write kind, effective address, access width or byte mask, and read/write data for this instruction |
| Trap/exit status | Defined outcome associated with the instruction; the exit sentinel is complete only once retired |

Comparing `wb_pc` with the next instruction's PC, a fetch-stage PC, or a live MEM-stage bus signal is not an equivalent retirement comparison. For a complete architectural check, compare the memory effects as well as register writeback. A trace can reconstruct the architectural state, or the bridge can expose full state snapshots at retirement.

## Current status and blockers

`gooney-tui cosim` is wired to preload instruction words and compare the current WB PC, instruction, register-write enable, destination, and result. It waits for `wb_exit_done`. It does **not yet compare general memory effects, full architectural state, or exception causes**.

The HDL team's reported implementation is not yet an instruction-executing RV64I target:

- `xzxt_fetch` still selects execution control from a hardcoded micro-op ROM; the loaded instruction word is not yet decoded into the pipeline operation.
- The reported instruction buffer has eight entries, while the current smoke image has ten words.
- `xzxt_load_insn` was reported to toggle the clock and advance simulation time during loading. Preload must not execute instructions or move PC/pipeline state.
- The reported decoder treats `SLTI` and `SLTIU` as addition rather than their required signed and unsigned comparisons.

These are HDL implementation gaps, not reasons to weaken the oracle comparison. A successful bridge build only proves that the native simulation artifacts link; it does not prove instruction-level agreement. The current smoke test becomes meaningful after the HDL fetch/decode/execute path runs the same loaded RV64I words with correct semantics.

## Shared program and exit convention

Co-simulation currently accepts a raw, little-endian stream of 32-bit instructions loaded at `0x80000000`. This matches Gooney's current execution environment: RV64 integer registers, fixed 32-bit instruction fetch, no compressed (`C`) extension, no ELF loader, and no privileged CSR state.

The firmware team's smoke image `tests/imm_logic_cosim.bin` contains ten words. It is generated externally and ignored by Git, so obtain or regenerate it before running the command below. It replaces the original workload's final `ECALL` with a store to `0x00000000FFFFFF80`. The HDL asserts `wb_exit_done` when that sentinel store reaches WB. The reference harness treats the sentinel as a memory-mapped test exit rather than ordinary RAM.

The HDL preload sequence must:

1. Initialize and hold reset so PC and pipeline-valid state remain reset.
2. Have `xzxt_load_insn` drive only the preload port; it must not itself toggle the simulation clock, advance time, or release reset.
3. If the instruction memory is synchronous, apply its required write edge in a dedicated preload phase while the core remains held in reset. Ensure reset logic does not erase the writes.
4. Preserve the loaded instruction memory when reset is released.
5. Begin normal stepping only after preload is complete; no instruction may retire during loading.

Instruction memory must hold the whole image and must not alias out-of-range addresses. Both implementations must start from the same register and memory contents.

## Smoke test

Build the bridge in the HDL project:

```bash
make sim_bridge
```

Then, from the `gooney-emu` workspace root, run:

```bash
cargo run -p gooney-tui -- preflight \
  --binary tests/imm_logic_cosim.bin

cargo run -p gooney-tui -- cosim \
  --binary tests/imm_logic_cosim.bin \
  --steps 1000
```

The preflight confirms that the image has the expected raw format and that the Gooney software model can reach its exit store. It does not launch or validate the HDL.

`--steps` is an RTL cycle budget, not an instruction count. Increase it if the RTL has not retired the sentinel by the limit; a timeout must remain an incomplete/failing run, never a pass.

The first retirements should be:

| # | PC | Instruction | Expected result |
|---:|---:|---|---|
| 1 | `0x80000000` | `0x00A00093` — `addi x1,x0,10` | `x1 = 10` |
| 2 | `0x80000004` | `0x00F0A113` — `slti x2,x1,15` | `x2 = 1` |
| 3 | `0x80000008` | `0x0050B193` — `sltiu x3,x1,5` | `x3 = 0` |

For this image, an early mismatch in PC or instruction points to preload, reset, pipeline metadata, or instruction-fetch/decode alignment. A correct PC/instruction with a wrong result points to instruction semantics or datapath behavior.

### Co-simulation result and divergence specification

The harness is fail-fast: the first mismatch ends the run and returns a non-zero status. A `DIVERGENCE` report must identify the RTL cycle and expected retirement ordinal, name the mismatched field, show its expected and observed values, print both retirement records as far as the current bridge can observe them, include the last matching retirement, and give a short list of relevant RTL areas to inspect. Diagnostics are investigation guidance, not proof of a root cause.

| Outcome | Required meaning and diagnostic |
|---|---|
| `DIVERGENCE` | A valid RTL WB record disagreed with the next software-model retirement. Report cycle, retirement ordinal, field, expected/RTL records, previous matching record, and a targeted hint. |
| `INCOMPLETE` | The cycle budget ended before the WB exit sentinel. Report the budget, number of matching retirements, next expected reference PC/instruction when available, current RTL fetch PC, and last matching RTL record. This is never a pass. |
| Premature exit | RTL asserted `wb_exit_done` before the reference stream retired the sentinel. Report the current WB PC/instruction and check sentinel detection and MEM-to-WB exit tracking. |
| Reference trap/error | The software oracle could not execute the expected instruction. Report retirement ordinal, PC, instruction, and trap/error text; do not label this an RTL mismatch. |
| `PASS` | The compared WB records matched through the retired exit sentinel. State explicitly that only the listed retirement fields were checked. |

The current harness compares WB PC, instruction, register-write enable, destination for expected register writes, and writeback value for expected register writes. It identifies completion through `wb_exit_done`. It does not yet compare general memory transactions, full register/memory snapshots, trap causes, or a persisted cycle trace. Raw RTL fields printed for context are not necessarily validated fields. Missing retirements or a stalled pipeline are detected as an incomplete run when no later matching commit or exit sentinel arrives; duplicated/out-of-order retirements appear as a PC or instruction divergence.

## Derisking plan before synthesis

Use layered checks so failures are small and diagnosable:

1. **Interface preflight:** Check binary format/size, supported ISA subset, exit convention, native archive, and required FFI symbols before launching RTL.
2. **Instruction smoke tests:** Compare short directed programs, beginning with arithmetic and the first three records above.
3. **Architectural regression:** Add one or more cases for every supported instruction encoding, signed/unsigned edge cases, branches and jumps, loads/stores, and traps.
4. **Pipeline scenarios:** Exercise dependent instructions, load-use stalls, forwarding, taken-branch flushes, and back-to-back commits. Compare state at retirement; separately check that stalls and flushes do not create phantom commits or duplicate side effects.
5. **Reset and initialization:** Verify reset state, boot PC, no commit during reset, first valid retirement, and repeatable reload/run cycles.
6. **Seeded randomized testing:** Generate legal programs from the supported subset, compare them to Gooney, and preserve the seed plus traces for every failure.
7. **Pre-synthesis handoff:** Run Verilator lint/elaboration and the directed/regression suite. Preserve tool versions, firmware hashes, run configuration, pass/fail summary, and mismatch traces.

Simulation reduces functional risk. It does not establish FPGA timing, resource use, clock closure, or implementation behavior; synthesis and later FPGA checks are still required for those questions.

## Command surface and roadmap

`gooney-tui preflight --binary <IMAGE>` checks raw-image shape and verifies that the software reference can reach the exit store. It does not check the HDL toolchain or bridge artifacts. `gooney-tui test` runs software-only `gooney-core` tests. `gooney-fpga preflight` now checks tool versions, native bridge archives, and the TUI link; `gooney-fpga regression` runs images from a directory or CSV manifest through software preflight and cosim. Suite-level HDL workflows belong in `gooney-fpga`.

| `gooney-fpga` command / status | Purpose |
|---|---|
| `preflight` — implemented | Validate HDL tools and bridge artifacts; optionally build bridge and check an image through the software oracle |
| `regression` — implemented | Run each `.bin` directory/CSV manifest case through TUI preflight and cosim |
| `trace` — not implemented | Save normalized, retirement-aligned software and RTL records for comparison |
| `coverage` — planned | Report observed opcode/funct variants, branch outcomes, memory widths, and scenario coverage |
| `reset-check` — not implemented | Check reset sequencing and initial architectural state through bridge controls/status |
| `fuzz` — planned | Generate reproducible legal instruction streams and replay minimized mismatches |
| `report` — planned | Collect tool versions, image hashes, results, and first-failure artifacts for pre-synthesis review |

Trace, reset-test, and CRV command entries currently return not-implemented errors and create no mock evidence. `gooney-tui diff` and `fuzz` also return explicit not-implemented errors. `analyze` only reports HDL file presence; it does not validate RTL behavior. See [checklist.md](checklist.md) for checklist status and command examples, [ARCHITECTURE.md](../ARCHITECTURE.md) for the software model, and [tests/README.md](../tests/README.md) for core-test instructions.
