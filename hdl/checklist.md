# Gooney HDL Validation Checklist Before First Synthesis

Use this checklist to reduce functional and integration risk in the Gooney TRL4 HDL prototype before its first FPGA synthesis. Gooney-emu is the software architectural oracle; the HDL is the design under test. A passing co-simulation is useful evidence, but it does not establish a TRL, timing closure, FPGA resource use, or board-level behavior.

## Command ownership and status

- **`gooney-tui`** owns the direct, single-image `cosim` command and the Gooney software reference model.
- **`gooney-fpga`** should own HDL toolchain preflight, multi-image regressions, RTL trace capture/diff, reset scenarios, constrained-random HDL testing, coverage, and the pre-synthesis report. These workflows coordinate tests and may call a shared cosimulation runner.
- **`gooney-core`** supplies the software execution oracle. Its own tests validate the emulator, not the HDL.

Status key: **Implemented (limited)** means an executable command exists but covers only the stated checks; **Planned** means there is no usable command yet; **Not implemented** means the command returns an explicit error instead of claiming a result.

| Workflow | Command / owner | Status |
|---|---|---|
| Software-model regression | `cargo test -p gooney-core` or `cargo run -p gooney-tui -- test` | Implemented for the listed core tests; software only |
| Firmware/image preflight against software oracle | `cargo run -p gooney-tui -- preflight --binary <IMAGE>` | Implemented (checks image format and reachable software exit path; no RTL/toolchain check) |
| One image, RTL versus oracle | `cargo run -p gooney-tui -- cosim ...` | Implemented (limited retirement comparison) |
| HDL/toolchain and bridge preflight | `cargo run -p gooney-fpga -- preflight ...` | Implemented (checks tools/archives, links TUI, optionally checks image; not a behavioral test) |
| Directed multi-image RTL regression | `cargo run -p gooney-fpga -- regression --manifest ...` | Implemented (basic runner); delegates cases to TUI preflight and limited cosim, requires a ready HDL bridge |
| RTL retirement/cycle trace and diff | `gooney-fpga trace` / `diff` | Not implemented; commands return errors, TUI `diff` also returns an error |
| Reset and initialization checks | Future `gooney-fpga reset-check` | Not implemented; current `reset-test` returns an error instead of reporting passes |
| Seeded random instruction testing | Future `gooney-fpga fuzz --seed ...` | Not implemented; TUI `fuzz` and FPGA `crv` return errors without running tests |
| Coverage and handoff report | Future `gooney-fpga coverage` / `report` | Planned |

Do not count software preflight or software tests as HDL passes. `gooney-tui test` runs software-only `gooney-core` tests; it does not test HDL. `gooney-tui preflight` checks the firmware against the software oracle but not the bridge/toolchain. `gooney-tui analyze` only scans for HDL files. `gooney-fpga preflight` checks environment/build readiness, not RTL correctness. `gooney-fpga crv`, trace, and reset-test currently return not-implemented errors and produce no validation evidence.

## 0. Establish the HDL can execute the test image

Before using co-simulation as an instruction validator, confirm the HDL:

- [ ] Fetches the loaded raw 32-bit instruction and decodes it into the pipeline operation. A built-in micro-op ROM that controls execution does not validate the loaded firmware.
- [ ] Has instruction memory capacity for the entire image, with bounds checks and no address aliasing.
- [ ] Preserves preloaded instructions across reset release. Preload must not advance normal execution, PC, or pipeline state.
- [ ] Carries `pc` and raw `insn` metadata through to WB alongside `wb_commit`.
- [ ] Implements the tested RV64I semantics correctly, including signed `SLTI` and unsigned `SLTIU` comparisons.
- [ ] Retires the test exit sentinel and asserts `wb_exit_done` at the specified retirement point.

The HDL team reports that preloaded-instruction priority, 64-word IMEM, reset-safe preload, WB metadata, the tested immediate operations, and retirement-aligned memory events are implemented. The original smoke image and expanded eight-case memory/hazard regression pass. The broader validation gate remains open for other RV64I encodings, branches/jumps, traps, reset/reload scenarios, randomized tests, and full architectural-state comparison. See [COSIM.md](COSIM.md) for the current test scope and results.

## 1. Software oracle baseline

Run from the `gooney-emu` repository root:

```bash
cargo test -p gooney-core
```

- [ ] All core tests pass.
- [ ] The software model supports every instruction and behavior present in the HDL firmware suite.
- [ ] Unsupported instructions trap clearly; do not treat an oracle trap as an RTL pass.

These tests establish the reference model baseline only. They do not exercise the Verilated HDL.

The equivalent TUI command is:

```bash
cargo run -p gooney-tui -- test
```

It runs the same software-only Cargo test target.

## 1a. Preflight the firmware image

Before starting RTL, use the TUI preflight to validate image shape and execute the reachable path in the software oracle through the co-simulation exit store:

```bash
cargo run -p gooney-tui -- preflight \
  --binary tests/imm_logic_cosim.bin
```

- [ ] The image is nonempty, word-aligned, and fits the current instruction-address contract.
- [ ] The Gooney reference model reaches the exit store without trapping, halting early, or exhausting the instruction budget.

This is a firmware/oracle preflight only. It does not run the HDL or verify the bridge. The separate HDL/toolchain preflight remains planned for `gooney-fpga`.

## 2. Build and preflight the RTL bridge

In the HDL project, build the native simulation bridge:

```bash
make sim_bridge
```

- [ ] Veryl generation/elaboration and Verilator compilation complete without errors.
- [ ] The bridge library exports every FFI symbol used by `gooney-tui`.
- [ ] Record HDL revision, tool versions, build command, and bridge artifact path/hash.

Run the automated environment check after building or with `--build-bridge` to ask it to build:

```bash
cargo run -p gooney-fpga -- preflight \
  --hdl-project ../hdl-project \
  --binary tests/imm_logic_cosim.bin \
  --build-bridge
```

This checks tool versions, required archives, and the `gooney-tui` native link; the optional binary is checked by the software oracle. A successful preflight proves build readiness only, not correct instruction execution.

## 3. Run the directed co-simulation smoke image

Obtain the externally generated `tests/imm_logic_cosim.bin` image (it is ignored by Git), then run from the emulator repository root:

```bash
cargo run -p gooney-tui -- cosim \
  --binary tests/imm_logic_cosim.bin \
  --steps 1000
```

`--steps` is an RTL clock-cycle limit, not an instruction count. The current harness compares valid WB records for PC, instruction, register-write enable, destination, result, and retirement-aligned memory events, then requires the exit sentinel to retire.

- [ ] The first three retirements match: `addi x1,x0,10` gives `x1=10`; `slti x2,x1,15` gives `x2=1`; `sltiu x3,x1,5` gives `x3=0`.
- [ ] The harness reaches the WB exit sentinel and reports `PASS`.
- [ ] Save the full command, firmware hash, cycle count, retirement count, and console output.

Current comparison gaps: full architectural-state snapshots, RTL trap causes, and persisted retirement/cycle traces are not compared. Directed memory images and the example regression manifest are documented in [tests/README.md](../tests/README.md); generate the images with `python3 tests/cosim/generate_images.py`. A timeout or zero-retirement run is incomplete, never a pass. See [COSIM.md](COSIM.md) for the current memory-path divergences and output requirements.

## 4. Build a directed architectural regression suite

**Owner: `gooney-fpga regression`.** The basic runner is implemented for `.bin` directory scans and a simple CSV manifest. For each case, it runs TUI firmware preflight then RTL/software cosim; the HDL bridge must be built and linked. The initial-state field is case metadata; this runner does not verify the RTL register-file reset state.

The directed memory manifest is [tests/cosim/manifest.memory.csv](../tests/cosim/manifest.memory.csv). It currently passes all eight directed cases. Keep extending it with tests for newly implemented instruction families and scenarios.

The generated [AUIPC/OP forwarding image](../tests/cosim/generate_images.py) passes bounded cosimulation with `--retirements 8`; it covers `AUIPC`, selected RV64I OP/OP-IMM arithmetic, compares, shift, and dependent forwarding. Custom-0 decode is not yet oracle-validated because the current Gooney sample only models `GOONEY_ADD`; specify and implement the operation/flag contract before marking the custom-0 slice complete.

- [ ] Populate the manifest with all firmware images, scenario tags, and appropriate cycle budgets.
- [ ] Include every implemented instruction encoding and signed/unsigned boundary cases.
- [ ] Include branches, jumps, loads/stores of each supported width, traps, and custom opcodes if in scope.
- [ ] Confirm per-image results and process status reflect preflight/cosim failures and timeouts correctly.
- [ ] Persist the first mismatch, image hash, and run configuration for later reproduction.

Manifest format (`image,isa,initial_state,exit,tags,steps`; paths relative to the manifest):

```csv
image,isa,initial_state,exit,tags,steps
../imm_logic_cosim.bin,RV64I,zeroed,sentinel,immediate-arithmetic,1000
```

Run:

```bash
cargo run -p gooney-fpga -- regression --manifest tests/cosim/manifest.example.csv
```

## 5. Exercise pipeline scenarios

**Owner: `gooney-fpga` scenario tests using Verilator/Cocotb or the bridge.**

- [ ] Back-to-back independent and dependent instructions.
- [ ] ALU forwarding and load-use stalls.
- [ ] Taken and not-taken branches, redirects, and flushes.
- [ ] Stalls and flushes do not create phantom or duplicate commits.
- [ ] Stores and other side effects occur exactly once.
- [ ] Commit order and architectural effects match Gooney at retirement.

No command currently runs these scenarios against the prototype. `gooney-tui cosim` can compare one firmware stream but has no scenario manifest or coverage accounting.

## 6. Check reset and initialization

**Owner: future `gooney-fpga reset-check`.** The existing `gooney-fpga reset-test --cycles N` currently returns a not-implemented error; it does not control or inspect the HDL.

- [ ] PC resets to `0x80000000`.
- [ ] Pipeline valid/commit state is clear during reset; no instruction retires while held in reset.
- [ ] Preloaded instruction memory survives reset release.
- [ ] First valid retirement has the expected PC and instruction.
- [ ] Repeated reset, reload, and run cycles produce the same result.

Planned command shape (not currently implemented):

```bash
cargo run -p gooney-fpga -- reset-check --iterations 100
```

## 7. Add reproducible randomized testing

**Owner: `gooney-fpga fuzz` (planned), with instruction generation/reference execution from `gooney-core`.**

- [ ] Generate only legal programs within the implemented ISA subset and valid memory bounds.
- [ ] Record the seed, firmware bytes/hash, initial state, and tool configuration.
- [ ] Compare retirement records and fail on mismatch, trap disagreement, or timeout.
- [ ] Save a replayable failing image and reduce it to a small reproducer where practical.

Planned command shape (not currently implemented):

```bash
cargo run -p gooney-fpga -- fuzz --seed 12345 --programs 100
```

## 8. Produce the pre-synthesis evidence bundle

**Owner: `gooney-fpga report` (planned).**

- [ ] HDL lint/elaboration and bridge build results.
- [ ] Directed regression and pipeline scenario results.
- [ ] Reset and randomized-test results, including seeds.
- [ ] Firmware and HDL revision/hash, simulator/tool versions, and command lines.
- [ ] Pass/fail/incomplete counts, first-divergence summaries, and trace/waveform locations.
- [ ] Open failures listed explicitly; no missing test or timeout is counted as pass.

Simulation can reduce functional risk before synthesis. It does not establish timing closure, FPGA resource usage, power, or board behavior; those require later implementation and hardware checks.

## Run record

For each validation attempt, retain at least:

```text
Date/time:
Gooney-emu revision:
HDL revision:
Firmware image and SHA-256:
Veryl / Verilator / Cocotb versions:
Commands:
Result: PASS / FAIL / INCOMPLETE
Retirements / cycles:
First mismatch or failure detail:
Trace / waveform / log locations:
```

