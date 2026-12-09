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

## Other existing files

- `firmware.bin` is 46 bytes. The current core fetches fixed 32-bit instructions and does not implement compressed (`C`) instructions. This image is therefore not a core test until its contents and format are confirmed or the core gains C support.
- `compliance/` is currently empty; no architectural compliance suite is wired in.
- `testthis.md` contains older `gooney-fpga` command notes. It is not part of `cargo test -p gooney-core`.
