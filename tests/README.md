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

The lane-offset cases deliberately place byte, halfword, and word accesses at offsets 1, 2, and 4 within a 64-bit memory word. They verify that the architectural address selects the correct byte lanes. The current bridge reports the expected shifted masks and write data for these stores. Run cases individually while debugging, or use the manifest for the complete set.

Latest RTL regression result: all eight images passed software preflight and RTL co-simulation. The suite covers aligned widths, byte-lane offsets, register-file store data, store-after-load address handling, load-use dependency, and sentinel retirement. See [hdl/COSIM.md](../hdl/COSIM.md) for the scope and remaining validation gaps.

## AUIPC and OP forwarding image

The generator also writes `tests/cosim/auipc_op_fwd.bin`, a straight-line eight-instruction image covering `AUIPC`, `ADD`, `SUB`, `XOR`, `SLLI`, `SLT`, and `SLTU` with dependent operands. It has no exit sentinel, so use bounded retirement mode:

```bash
cargo run -p gooney-tui -- cosim \
  --binary tests/cosim/auipc_op_fwd.bin \
  --steps 100 \
  --retirements 8
```

Latest result against the HDL bridge: 8/8 WB retirements matched. The SLLI result is `0x0000000200004040`.

## Other existing files

- `firmware.bin` is 46 bytes. The current core fetches fixed 32-bit instructions and does not implement compressed (`C`) instructions. This image is therefore not a core test until its contents and format are confirmed or the core gains C support.
- `compliance/` is currently empty; no architectural compliance suite is wired in.
- `testthis.md` contains older `gooney-fpga` command notes. It is not part of `cargo test -p gooney-core`.
