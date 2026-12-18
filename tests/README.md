# Core and Co-Simulation Tests

## Gooney core execution tests

The Rust integration suite is stored in `tests/gooney_core_execution.rs` and is registered as a `gooney-core` test target in `crates/gooney-core/Cargo.toml`. Run it with:

```bash
cargo test -p gooney-core
```

These tests execute encoded instructions through the real decoder and check register state, PC changes, memory effects, traps, and the VM halt/timeout behavior. They are software-model tests; they do not require the HDL bridge.

## HDL co-simulation image

`imm_logic_cosim.bin` is an externally generated raw, little-endian sequence of ten 32-bit instructions. It contains immediate arithmetic followed by a store to the HDL exit sentinel at `0x00000000FFFFFF80`. Firmware binaries under `tests/` are ignored by Git, so obtain or generate this image from the firmware workflow before running the command. Run it only after the HDL fetch/decode pipeline executes loaded RV64I instructions:

```bash
cargo run -p gooney-tui -- cosim \
  --binary tests/imm_logic_cosim.bin \
  --steps 1000
```

## Directed memory and hazard images

Generate reproducible raw images for load/store width and signedness checks, an `SD`/`LD` round trip, back-to-back forwarding, a load-use dependency, and byte/halfword/word lane-offset checks:

```bash
python3 tests/cosim/generate_images.py
```

The generated `.bin` files are ignored by Git. Run a single case with:

```bash
cargo run -p gooney-tui -- cosim \
  --binary tests/cosim/load_store_hazards.bin \
  --steps 1000
```

Or run the generated cases through the current multi-image runner:

```bash
cargo run -p gooney-fpga -- regression \
  --manifest tests/cosim/manifest.memory.csv
```

The supported HDL manifest includes signed/unsigned load and store-readback cases for byte, halfword, and word accesses that fit within one aligned 64-bit beat: `(effective_address & 7) + width_bytes <= 8`. The generator retains eight cross-beat images in `manifest.memory.unsupported.csv`, explicitly outside the current HDL contract. Gooney's software model continues to combine bytes across these boundaries; a mixed software/HDL integration must route such accesses to the Gooney software/JIT fallback. The `cosim` runner itself has no dynamic fallback.

The current bridge diverges on all eight retained cases: halfword load/readback at offset 7 and word load/readback at offsets 5, 6, and 7. They are not silently removed or counted as supported passes. See [the pre-synthesis evidence report](../cosim-artifacts/trl4-evidence-20261218.md) for the current bridge results.

The new fault-recovery image places an illegal custom-0 instruction before younger register and store operations. Verify fault containment and resume at the legal instruction at `0x8000001C` with:

```bash
cargo run -p gooney-tui -- cosim \
  --binary tests/cosim/fault_recovery.bin \
  --steps 1000 \
  --fault-recovery-pc 0x8000001c
```

See [hdl/COSIM.md](../hdl/COSIM.md) for the scope and remaining validation gaps.

The fault-recovery run matched the illegal event, confirmed suppressed commit/register/memory/flag effects, redirected to `0x8000001C`, and retired the recovery instruction and exit sentinel. The control schedule also passed 24-cycle lockstep and deterministic reset/reload checks, with calibrated load-use collisions on branch+flush, branch-only, and flush-only cycles.

## AUIPC and OP forwarding image

The generator also writes `tests/cosim/auipc_op_fwd.bin`, a straight-line eight-instruction image covering `AUIPC`, `ADD`, `SUB`, `XOR`, `SLLI`, `SLT`, and `SLTU` with dependent operands. It has no exit sentinel, so use bounded retirement mode:

```bash
cargo run -p gooney-tui -- cosim \
  --binary tests/cosim/auipc_op_fwd.bin \
  --steps 100 \
  --retirements 8
```

Latest result against the HDL bridge: 8/8 WB retirements matched. The SLLI result is `0x0000000200004040`.

## Custom-0 boundary and malformed-encoding cases

Generate the focused mixed image and malformed variants with:

```bash
python3 tests/cosim/generate_custom0_edge_images.py
```

Run the all-legal boundary/forwarding image through the existing lockstep runner:

```bash
cargo run -p gooney-tui -- cosim \
  --binary tests/cosim/custom0_boundary_stress.bin \
  --steps 1000
```

The generator also creates `custom0_boundary_invalid_{updflag,evalcond,subreg}.bin`. Each keeps the legal prefix, adds one malformed encoding, then places younger GPR, flag, and store operations behind it. Run each with `--fault-drain-cycles 5` to check illegal reporting and suppression; the existing standalone malformed images in the same generator cover the individual encoding rules.

Latest run against the bridge: the 56-retirement legal image and all 7 signed/unsigned OP/OP-IMM boundary comparisons passed. Malformed tests passed **18/18** with Gooney trap matches and five-cycle side-effect drains: UPDFLAG **6/6**, SUBREG **7/7**, and EVALCOND **5/5**. Valid SUBREG lanes passed 15/15 standalone images and the 21-retirement aggregate; EVALCOND passed all 16 conditions; the existing UPDFLAG edge set passed 9/9 images. The `rd=x0` discard checks and ALU forwarding/load-use sequence in the mixed image also matched.

An earlier run of `custom0_boundary_updflag_forward.bin` diverged at cycle 6, retirement 4: Gooney expected flags `0x55`, while RTL reported `eflags_raw=0x56` (architectural mask `0x54`). The ADD and INC results matched, but the carry flag was lost on the back-to-back INC. This failure was superseded by a directed rerun on bridge SHA-256 `7eeb5d5d025e1f0413c4e34ea6baf5e19d70d48a6d9ecb3967cedee3baacb045`: all 8 retirements matched and the image reached the exit sentinel. See the [paginated HDL sign-off report](../cosim-artifacts/signoff/README.md) and its [evidence bundle](../cosim-artifacts/trl4-evidence-20261218.md).

## Cycle-driven control flow and reset/reload

The directed scenario runner drives bridge inputs on each cycle, including both redirect modes (`branch_taken=1` with `flush=1` and `flush=0`), checks retirement records against Gooney, and repeats the run after same-instance reset/reload and destroy/init. The bridge must export `gooney_sim_set_reset(int)` and `gooney_sim_tick(void)` in addition to the existing ABI.

Generate the mixed arithmetic, memory, and custom-0 image, then run its per-cycle CSV schedule:

```bash
python3 tests/cosim/generate_images.py
cargo run -p gooney-tui -- cosim-scenario \
  --binary tests/cosim/custom0_control_flow.bin \
  --schedule tests/cosim/control_flow_schedule.csv
```

The schedule format is `cycle,branch_taken,target_pc,stall,flush,expect_load_use`; cycle numbers must be contiguous, and redirect targets must point to aligned words in the loaded image. Marked load-use cycles are first replayed with branch, flush, and external stall suppressed; the test requires the fetch PC to hold, establishing the internal load-use hazard before exercising the collision. The schedule covers load-use with branch+flush, branch without flush, and flush without branch. Reset assertions check reset PC, flags, no commit/illegal event, and no WB or live memory access. A passing run also requires cycle observations to match across both reset/reload paths.

## Other existing files

- `firmware.bin` is 46 bytes. The current core fetches fixed 32-bit instructions and does not implement compressed (`C`) instructions. This image is therefore not a core test until its contents and format are confirmed or the core gains C support.
- `compliance/` is currently empty; no architectural compliance suite is wired in.
- `testthis.md` contains older `gooney-fpga` command notes. It is not part of `cargo test -p gooney-core`.
