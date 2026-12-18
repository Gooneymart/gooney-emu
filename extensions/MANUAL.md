# Using the `custom-*` extension folders

The extension folders let you experiment with **software behavior for RISC-V custom opcodes** in `gooney-core`. They are for learning and emulator execution; they do not implement or validate HDL. The project custom-0 oracle runs by default; connecting a slot-0 plugin overrides it for interactive experiments.

## Slot mapping

The slot name determines which RISC-V custom opcode is sent to the extension handler. The opcode in your test program must match the slot you connect.

| Folder / command slot | Instruction opcode | Plugin loaded by `gooney-core` |
|---|---:|---|
| `custom-0` | `0x0B` | `crates/gooney-core/plugins/slot_0.so` |
| `custom-1` | `0x2B` | `crates/gooney-core/plugins/slot_1.so` |
| `custom-2` | `0x5B` | `crates/gooney-core/plugins/slot_2.so` |
| `custom-3` | `0x7B` | `crates/gooney-core/plugins/slot_3.so` |

## What goes inside a slot

Each `extensions/custom-*` folder is a slot. `connect` looks for a **nested Rust project** directly inside that slot and builds it as the slot's plugin. The sample project is `extensions/sample/gooney-example/`.

For example, after copying the sample into `custom-1`, the important files are:

```text
extensions/custom-1/
├── Cargo.toml                 # Slot placeholder; connect does not build this manifest
├── .connected                 # Created by connect after a successful build
└── gooney-example/
    ├── Cargo.toml             # Nested plugin project
    ├── src/lib.rs             # Custom instruction behavior
    └── test/
        ├── gen_test.py        # Generates a slot-matched raw instruction image
        ├── test_instruction.S # Assembly reference for the custom-0 encoding
        └── test_instruction   # Generated binary
```

Use one extension project per slot. `connect` selects a nested Cargo project from the slot directory; it does not combine multiple extension projects in the same slot.

## Copy, connect, and run the example

Run these commands from the repository root. This example uses `custom-1`, whose opcode is `0x2B`:

```bash
cp -r extensions/sample/gooney-example extensions/custom-1/gooney-example
python3 extensions/custom-1/gooney-example/test/gen_test.py --slot custom-1
cargo run -p gooney-tui -- connect custom-1
cargo run -p gooney-tui -- run extensions/custom-1/gooney-example/test/test_instruction
```

The program sets `x1 = 10` and `x2 = 20`, executes `GOONEY_ADD x3,x1,x2`, then exits with `ECALL`. Expected output includes:

```text
[gooney-example] GOONEY_ADD: x3 = 0xA + 0x14 + 0x42 = 0x60
```

The final CPU register dump should show `x03` equal to `0x0000000000000060`.

The generator defaults to `custom-0`. When using another slot, pass the same slot to both the generator and `connect`. It also accepts `--output <path>` if you want to place the binary elsewhere:

```bash
cp -r extensions/sample/gooney-example extensions/custom-2/gooney-example
python3 extensions/custom-2/gooney-example/test/gen_test.py --slot custom-2
cargo run -p gooney-tui -- connect custom-2
cargo run -p gooney-tui -- run extensions/custom-2/gooney-example/test/test_instruction
```

Choose a slot that does not already contain a nested project before copying. `custom-0` may already have a local, Git-ignored example. To refresh that existing copy, copy the sample contents into it:

```bash
cp -r extensions/sample/gooney-example/. extensions/custom-0/gooney-example/
python3 extensions/custom-0/gooney-example/test/gen_test.py --slot custom-0
```

The `custom-0` assembly file shows the default opcode `0x0B`. The Python generator is the source of truth for binaries for all four slots.

## Changing the instruction

The example handler in `gooney-example/src/lib.rs` receives the raw 32-bit instruction and mutable CPU state. It extracts `rd`, `rs1`, `rs2`, `funct3`, and `funct7`; computes `rd = rs1 + rs2 + 0x42`; writes the destination register; advances the PC by four bytes; and prints the result.

Try changing the arithmetic or assigning other `funct3`/`funct7` values to new operations. Regenerate a test image that encodes the desired fields, then reconnect after changing Rust code so the plugin is rebuilt:

```bash
cargo run -p gooney-tui -- connect custom-1
cargo run -p gooney-tui -- run extensions/custom-1/gooney-example/test/test_instruction
```

The sample traps on unsupported `funct3` or `funct7` values so an unimplemented encoding is visible.

## How connection works

`connect <slot>` runs the current linter checks, builds the nested project in release mode, copies its shared library to the slot-specific plugin path in the table, and creates `extensions/<slot>/.connected`. The emulator loads that plugin when both the marker and matching shared library are present. Build and run from the repository root so these paths resolve correctly.

If `connect` fails, it returns an error and a non-zero command status. Check the Rust compiler output, the nested project's `Cargo.toml`, and that its `gooney-core` path dependency resolves. The linter is a basic source/file check, not an ISA correctness checker.

If execution reports `Unimplemented custom-N instruction`, verify all three items:

1. The program instruction uses the custom opcode for slot `custom-N` from the table.
2. `connect custom-N` completed successfully.
3. The slot contains `.connected` and the matching `slot_N.so` exists.

## Disconnecting extensions

```bash
cargo run -p gooney-tui -- reset
```

`reset` removes every slot's `.connected` marker and all packaged plugin libraries. It resets **all slots**, not just one.

## Scope and compatibility

- The sample models instruction behavior in software. It does not model cycles, pipelines, peripherals, FPGA resources, or HDL correctness.
- The plugin hook is an experimental Rust function-pointer interface, not a stable third-party binary ABI. Build extensions from this repository with the same Rust toolchain.
- Extensions run native code in the emulator process; only connect code you trust.
- The raw sample image contains fixed 32-bit instructions starting at `0x80000000`. The runner does not load ELF files or support the compressed (`C`) extension.

See [`sample/README.md`](sample/README.md) for the focused example guide, [`../EXTENSION.md`](../EXTENSION.md) for instruction-handler details, and [`../ARCHITECTURE.md`](../ARCHITECTURE.md) for the software model.
