# Gooney HDL Validation Checklist Before First Synthesis

Use this checklist to reduce functional and integration risk in the Gooney TRL4 HDL prototype before its first FPGA synthesis. Gooney-emu is the software architectural oracle; the HDL is the design under test. A passing co-simulation is useful evidence, but it does not establish a TRL, timing closure, FPGA resource use, or board-level behavior.

## Command ownership and status

- **`gooney-tui`** owns the direct, single-image `cosim` command and the Gooney software reference model.
- **`gooney-fpga`** should own HDL toolchain preflight, multi-image regressions, RTL trace capture/diff, reset scenarios, coverage aggregation, and the pre-synthesis report. `gooney-tui cosim-random` provides the deterministic seed-by-seed lockstep runner that higher-level workflows can coordinate.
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
| Reset and initialization checks | `gooney-tui cosim-scenario` | Implemented (limited directed reset/reload checks); separate `gooney-fpga reset-test` is not implemented |
| Seeded random instruction testing | `gooney-tui cosim-random --seed S --count N --len L` | Implemented (bounded mixed RV64I/custom-0 images; stops on first mismatch) |
| Coverage and handoff summary | `cosim-random` `summary.json` | Implemented (instruction/hazard opportunities and observed PC holds; no internal forwarding-wire probes) |

Do not count software preflight or software tests as HDL passes. `gooney-tui test` runs software-only `gooney-core` tests; it does not test HDL. `gooney-tui preflight` checks the firmware against the software oracle but not the bridge/toolchain. `gooney-tui analyze` only scans for HDL files. `gooney-fpga preflight` checks environment/build readiness, not RTL correctness. `gooney-fpga crv`, trace, and reset-test currently return not-implemented errors and produce no validation evidence.

## 0. Establish the HDL can execute the test image

Before using co-simulation as an instruction validator, confirm the HDL:

- [x] Fetches the loaded raw 32-bit instruction and decodes it into the pipeline operation, as checked by retirement lockstep.
- [ ] Has instruction memory capacity for the entire image, with bounds checks and no address aliasing.
- [x] Reset clears IMEM; reload the image after reset and verify preload does not advance normal execution, PC, or pipeline state.
- [x] Carries `pc` and raw `insn` metadata through to WB alongside `wb_commit`.
- [x] Implements the tested RV64I semantics correctly, including signed `SLTI` and unsigned `SLTIU` comparisons.
- [x] Retires the test exit sentinel and asserts `wb_exit_done` at the specified retirement point.

The HDL team reports that preloaded-instruction priority, 64-word IMEM, WB metadata, tested immediate operations, and retirement-aligned memory events are implemented. The eight cross-64-bit-beat memory cases are valid Gooney operations but explicitly outside the current HDL contract; they remain listed for software/JIT fallback and future HDL retesting. Gooney's byte-combining semantics are unchanged. The 48-case supported memory manifest, both random batches, and directed BEQ/JAL/UPDFLAG images all pass on bridge `7eeb5d5d...`. The eight unsupported cross-beat cases and full HDL testbench suite were not rerun on that bridge. See [the evidence report](../cosim-artifacts/trl4-evidence-20261218.md).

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

The supported directed memory manifest is [tests/cosim/manifest.memory.csv](../tests/cosim/manifest.memory.csv); its 48 cases passed against bridge `7eeb5d5d...`. Cross-beat cases are explicitly classified in [manifest.memory.unsupported.csv](../tests/cosim/manifest.memory.unsupported.csv). Each supported multi-byte access satisfies `(effective_address & 7) + width_bytes <= 8`. Gooney still implements full byte-combining behavior, and the integration contract routes unsupported HDL accesses to its software/JIT fallback.

The generated [AUIPC/OP forwarding image](../tests/cosim/generate_images.py) passes bounded cosimulation with `--retirements 8`; it covers `AUIPC`, selected RV64I OP/OP-IMM arithmetic, compares, shift, and dependent forwarding. The Gooney software oracle and retirement checker implement the confirmed custom-0 contract; custom-0 smoke, EVALCOND, SUBREG, standalone flag-edge, and targeted adjacent `UPDFLAG ADD` -> `INC` preserved-CF images have passed against the updated bridge.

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

**Owner: `gooney-tui cosim-scenario` using the Verilated bridge.**

- [x] Back-to-back independent and dependent instructions in directed images.
- [x] ALU forwarding and calibrated load-use stalls, including collisions with branch+flush, branch-only, and flush-only controls.
- [x] Back-to-back UPDFLAG operations forward the prior carry into INC/DEC preserved-CF behavior.
- [x] External redirects in both `flush=1` and `flush=0` modes.
- [x] Flush cycles suppress commits and checked WB/live memory side effects; redirected retirement order matches Gooney.
- [x] Stores and other side effects are compared at retirement for the tested cases.
- [x] Execute actual conditional branch and jump instructions; external redirects do not validate branch decode or taken/not-taken decision logic.

The 24-cycle schedule in [tests/cosim/control_flow_schedule.csv](../tests/cosim/control_flow_schedule.csv) is repeatable across same-instance reset/reload and destroy/init. The runner is directed and does not provide general scenario coverage accounting.

The directed taken-BEQ and JAL images pass on bridge `7eeb5d5d...`; BEQ redirects to `0x80000010`, and JAL writes the link value. These targeted results do not replace rerunning the full regression on that bridge; see the [2026-12-18 evidence report](../cosim-artifacts/trl4-evidence-20261218.md).

## 6. Check reset and initialization

**Owner: `gooney-tui cosim-scenario` using the bridge reset controls.** The separate `gooney-fpga reset-test --cycles N` command remains not implemented.

- [x] PC resets to `0x80000000`.
- [x] Pipeline valid/commit state is clear during reset; no instruction retires or memory/illegal side effect occurs while reset is held.
- [x] Reload instruction memory after reset (the current fetch reset clears IMEM); verify first valid retirement.
- [x] Repeated reset, reload, and run cycles produce the same result across same-instance and destroy/init lifecycles.

Run the directed scenario:

```bash
cargo run -p gooney-tui -- cosim-scenario \
  --binary tests/cosim/custom0_control_flow.bin \
  --schedule tests/cosim/control_flow_schedule.csv
```

## 7. Add reproducible randomized testing

**Owner: `gooney-tui cosim-random` for seed-by-seed lockstep; `gooney-fpga` may orchestrate batches and evidence.**

- [x] Generate deterministic mixed RV64I/custom-0 programs within the implemented subset and legal intra-word memory bounds.
- [x] Record seed range, command/environment parameters, Gooney revision, rustc version, and bridge path/SHA-256 in `summary.json`.
- [x] Compare retirement records; halt at first mismatch, trap disagreement, or timeout.
- [x] Save `failing.bin`, divergence, full GPR/flags snapshot, and cycle trace for a first failure.
- [x] Count RV64I/custom-0 categories, legal SUBREG pairs, forwarding opportunities, `rd=x0`, load-use holds, and fault containment in the batch summary.
- [x] Run and retain a fully passing multi-seed batch before synthesis sign-off; a detected mismatch remains a blocker.

To avoid comparing Gooney's unified image/data memory with the RTL's separate zero-initialized data RAM, generated loads and stores use `0x80001000`, outside the 256-byte firmware image and inside the RTL data RAM. On 2026-12-17, `make -C ../gooneymart_xzxt_hdl sim_bridge` rebuilt the bridge successfully and `make -C ../gooneymart_xzxt_hdl test_all` passed all seven HDL testbench targets; these are historical results. On bridge `7eeb5d5d...`, the fault-free and fault-injected random batches passed 50/50 each (10 injected faults contained), the supported memory manifest passed 48/48, and the directed BEQ/JAL/UPDFLAG images passed. The eight unsupported cross-beat cases and full HDL testbench suite were not rerun on this bridge. See the [evidence report](../cosim-artifacts/trl4-evidence-20261218.md) and retained logs. Cross-beat cases are explicitly unsupported by the HDL contract and routed to software fallback.

Forwarding-source counters are generated dependency opportunities because the bridge does not expose internal forwarding-select wires. Load-use counts are observed fetch-PC hold cycles with no external stall/redirect input. Do not interpret these as internal RTL signal coverage.

Example invocation:

```bash
GOONEY_SIM_LIB_DIR=/path/to/obj_dir \
GOONEY_COSIM_ARTIFACT_DIR=cosim-artifacts/preflight-random \
cargo run -p gooney-tui -- cosim-random \
  --seed 1 --count 50 --len 64 --steps 2000
```

## 8. Produce the pre-synthesis evidence bundle

**Owner: `gooney-fpga report` (planned).**

- [ ] Fresh HDL lint/elaboration and bridge build results for this evidence cycle.
- [x] Directed regression and pipeline scenario results, including known failures.
- [x] Reset and randomized-test results, including seeds, are retained in prior run records and current batch summaries.
- [x] Firmware hashes, bridge hash, simulator/tool versions, and command lines.
- [x] Pass/fail/incomplete counts, first-divergence summaries, and diagnostic/log locations.
- [x] Open failures listed explicitly; unrerun cases are identified and are not counted as passes.

Evidence report: [cosim-artifacts/trl4-evidence-20261218.md](../cosim-artifacts/trl4-evidence-20261218.md). The paginated reference version is [cosim-artifacts/signoff/README.md](../cosim-artifacts/signoff/README.md). The functional cosim gates recorded here pass on bridge `7eeb5d5d...`; overall synthesis clearance remains pending a fresh bridge build, HDL `test_all`, and lint/elaboration evidence on that revision.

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

