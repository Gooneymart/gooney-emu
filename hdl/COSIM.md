# Gooney Co-Simulation: Oracle Validation and Pre-Synthesis Risk Reduction

## Mission

Use Gooney-emu as a software oracle for early silicon IP. For the current target, run the same RV64I instruction image through the Gooney software model and the Verilated pipeline, compare architectural results at retirement, and catch functional and pipeline defects before FPGA synthesis.

The **co-simulation method is reusable; this command and adapter are not yet universal**. `gooney-tui cosim` currently expects the generic simulator bridge ABI, a 32-bit RV64 instruction stream, and WB/memory retirement signals. To support a different IP block, provide a matching reference model, input/program adapter, output/retirement adapter, and comparison contract. A decoder, ALU, LSU, or accelerator may need a transaction-level vector harness instead of this CPU retirement loop. Support for another RISC-V core likewise requires a core-specific adapter and the same custom-instruction contract; a RISC-V core does not automatically implement Gooney's custom opcodes.

For the current project, the HDL team's target is a custom-0 accelerator exercised through an RV64I execution shell; validation should focus on the supported accelerator contract and the base instructions needed to set up operands and observe results. Gooney-emu does not require that every future IP target be a complete RISC-V core. The broader project direction is to make its oracle/adapter pattern reusable across early silicon IP. Co-simulation can provide useful evidence for a TRL4 laboratory prototype, but a passing software/RTL comparison by itself does not assign a TRL or replace the project's broader validation evidence.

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

`gooney-tui cosim` compares WB PC, instruction, register-write enable, destination, and result, plus retirement-aligned memory read/write kind, effective byte address, byte-lane mask, and lane-shifted bus write data. The memory event is checked only on a valid WB retirement. Load values are checked through WB result. The harness waits for `wb_exit_done`. It does **not yet compare full architectural memory snapshots, exception causes, or pipeline traces**.

The simulator adapter supports preloaded-instruction priority, a 64-word instruction memory, reset-safe loading, and signed/unsigned `SLTI` operations. The runner links `libgooney_sim.so` from the directory selected by `GOONEY_SIM_LIB_DIR` and uses the generic C ABI described below.

The first smoke run matched retirements 1–6, then exposed a `LUI` mismatch at retirement 7. After the HDL team's `LUI` update, the rerun matched all ten retirements through the exit sentinel: `LUI` wrote `0x0000000010000000`, `SLLI` wrote `0x0000000100000000`, the following `ADDI` wrote `0x00000000FFFFFF80`, and the sentinel `SD` retired at cycle 12. That run predated the memory-event comparison. After adding A1 getters and checking the sentinel memory event, the smoke test still passes.

Directed load/store and hazard tests are generated by [tests/cosim/generate_images.py](../tests/cosim/generate_images.py). The supported HDL matrix is [manifest.memory.csv](../tests/cosim/manifest.memory.csv); it includes only accesses contained within one aligned 64-bit beat. The eight valid Gooney accesses that cross a beat boundary are explicitly listed in [manifest.memory.unsupported.csv](../tests/cosim/manifest.memory.unsupported.csv), outside the current HDL execution contract. Gooney continues to combine bytes across the boundary; a mixed software/HDL integration must route these accesses to the Gooney software/JIT fallback. The current `cosim` runner does not provide dynamic fallback.

The historical 56-image run had 48 matching cases and 8 lockstep divergences. Those eight cases were individually reproduced against the 2026-12-18 bridge; RTL returns only the portion available in the current beat while Gooney reads or writes across both beats. The revised 48-case supported manifest then passed against that bridge. The eight cross-beat cases are retained as explicit unsupported cases, not waived passes; a mixed integration must use the Gooney software/JIT fallback for them. See the [pre-synthesis evidence report](../cosim-artifacts/trl4-evidence-20261218.md) for results.

The supported memory cases cover all byte offsets 0..7, all within-beat halfword/word offsets, signed and unsigned loads, store readback, the existing `LD`/`SD` and forwarding cases, and sentinel retirement. The separate unsupported manifest preserves cross-beat store/readback cases so they remain visible and can be retested if the HDL contract expands.

The generated cycle-driven control scenario now checks three calibrated load-use collisions: `branch_taken=1, flush=1`, `branch_taken=1, flush=0`, and `branch_taken=0, flush=1`. Each collision is first replayed with external branch/flush/stall inputs suppressed and must hold fetch PC, then is run with the corresponding control asserted. The 24-cycle schedule matched Gooney and was deterministic across same-instance reset/reload and destroy/init. The generated illegal-instruction scenario also passed fault containment and flush+redirect recovery at `0x8000001C`, then retired the recovery instruction and exit sentinel.

Earlier reports record that the directed AUIPC/OP forwarding image matched all eight retirement records; custom-0 smoke, flag-edge, EVALCOND, and SUBREG checks passed; the mixed boundary image passed all 56 retirements; and 18 malformed UPDFLAG/SUBREG/EVALCOND cases matched Gooney traps with side effects suppressed. A separate run on bridge SHA-256 `4e3a4df2422501340b49615b46e3f0687ed2e3cbd29cfbc88ad69fd4ec08472b` found a `UPDFLAG SHL` flag mismatch at PC `0x80000084` (`0x4820800B`): Gooney flags `0x0`, RTL flags `0x4` (PF), RTL result `0x8`. That SHL case has not been rerun on the latest bridge. On bridge `7eeb5d5d025e1f0413c4e34ea6baf5e19d70d48a6d9ecb3967cedee3baacb045`, the adjacent `UPDFLAG ADD` -> `UPDFLAG INC` image passed, and directed BEQ/JAL instruction images passed: the taken BEQ redirected correctly and JAL wrote its link value. See [checklist.md](checklist.md) and the [paginated sign-off report](../cosim-artifacts/signoff/README.md) for current status and evidence.

## Shared program and exit convention

Co-simulation currently accepts a raw, little-endian stream of 32-bit instructions loaded at `0x80000000`. This matches Gooney's current execution environment: RV64 integer registers, fixed 32-bit instruction fetch, no compressed (`C`) extension, no ELF loader, and no privileged CSR state.

The firmware team's smoke image `tests/imm_logic_cosim.bin` contains ten words. It is generated externally and ignored by Git, so obtain or regenerate it before running the command below. It replaces the original workload's final `ECALL` with a store to `0x00000000FFFFFF80`. The HDL asserts `wb_exit_done` when that sentinel store reaches WB. The reference harness treats the sentinel as a memory-mapped test exit rather than ordinary RAM.

The current bridge lifecycle contract reported by the HDL team is:

1. `gooney_sim_init(config)` initializes the model and performs its initial reset.
2. `gooney_sim_set_reset(1)` holds `rst_n` low across `gooney_sim_tick()` and `gooney_sim_step()` calls until `gooney_sim_set_reset(0)` releases it. Reset returns the fetch PC to `0x80000000` and clears instruction memory and pipeline state.
3. Reload instructions with `gooney_sim_load_insn(addr, insn)` after reset; loading clears the held-reset state. Preload does not advance the architectural PC.
4. Normal execution uses `gooney_sim_step(..., stall=0, ...)`. Sample `wb_*` after each completed step and compare only when `wb_commit` is high. Stop only after `wb_exit_done` asserts for the retired sentinel store.

The generic C ABI uses `gooney_sim_*` symbols. Its exact C declarations and fixed-width types are in [`crates/gooney-tui/include/gooney_sim.h`](../crates/gooney-tui/include/gooney_sim.h); the current Rust binding expects every declared symbol to be exported. There are no structs and no status return codes in ABI version 1; boolean getters return zero or one. A different IP adapter can expose a different transaction API and reference-model interface rather than implementing unused CPU signals.

The smoke run has exercised this sequence through all ten retirements and observed the exit sentinel at WB. Its sentinel memory event matches the reported address, mask, and data. Reset is now explicitly held and checked with `gooney_sim_set_reset()`/`gooney_sim_tick()`; each reset clears instruction memory, so the harness reloads the image before execution. The scenario runner verifies both same-instance reset/reload and destroy/init repeatability. Full architectural state beyond the compared retirement fields remains unverified.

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

For directed images without an exit sentinel, `--retirements N` completes after exactly N matching WB retirements. This mode still compares each retirement against Gooney's software model; it is suitable for bounded straight-line instruction slices:

```bash
python3 tests/cosim/generate_images.py
cargo run -p gooney-tui -- cosim \
  --binary tests/cosim/auipc_op_fwd.bin \
  --steps 100 \
  --retirements 8
```

Latest result: eight retirements matched, including `SLLI x6,x5,2 = 0x0000000200004040` (the HDL team's pasted expected value had a missing hex digit).

The custom-0 oracle image can be run in bounded mode after the RTL implements the confirmed contract:

```bash
python3 tests/cosim/generate_images.py
cargo run -p gooney-tui -- cosim \
  --binary tests/cosim/custom0_smoke.bin \
  --steps 100 \
  --retirements 8
```

The software model expects `UPDFLAG ADD` at width 8 to produce flags `0x845`, `EVALCOND O/B/E` to write `1`, and `SUBREG` lane 0/1 to write `0x80`/`0`. This image and the requested custom-0 EVALCOND, SUBREG, and UPDFLAG edge suites have passed against the updated HDL bridge. The all-16 condition and all-16 lane runs are summarized above.

The first retirements should be:

| # | PC | Instruction | Expected result |
|---:|---:|---|---|
| 1 | `0x80000000` | `0x00A00093` — `addi x1,x0,10` | `x1 = 10` |
| 2 | `0x80000004` | `0x00F0A113` — `slti x2,x1,15` | `x2 = 1` |
| 3 | `0x80000008` | `0x0050B193` — `sltiu x3,x1,5` | `x3 = 0` |

Latest observed result: all ten retirements matched through the exit sentinel. `LUI` at `0x80000018` wrote `0x0000000010000000`; `SLLI` at `0x8000001C` wrote `0x0000000100000000`; `ADDI` at `0x80000020` wrote `0x00000000FFFFFF80`; and the `SD` sentinel at `0x80000024` retired at RTL cycle 12. `SLTI` and `SLTIU` produced `1` and `0`, respectively. This is a pass for the listed WB comparisons only; the harness does not validate the store's general memory effect.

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

The current harness compares WB PC, instruction, register-write enable, destination, and writeback value, plus WB memory read/write kind, effective address, byte-lane mask, and lane-shifted store data. For custom-0 retirements it also compares the architectural flag value after each commit. It identifies completion through `wb_exit_done` or a bounded retirement target. It does not yet compare full register/memory snapshots, trap causes, or a persisted cycle trace. Raw RTL fields printed for context are not necessarily validated fields. Missing retirements or a stalled pipeline are detected as an incomplete run when no later matching commit or completion condition arrives; duplicated/out-of-order retirements appear as a PC or instruction divergence.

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
