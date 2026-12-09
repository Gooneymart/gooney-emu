# Copyable Gooney Core Extension Example

This folder is a small **software-emulator extension** for learning how a custom RISC-V opcode can be decoded and given behavior by `gooney-core`. It is not an HDL example and does not validate FPGA logic.

The sample implements `GOONEY_ADD`:

```text
rd = rs1 + rs2 + 0x42
```

The included program sets `x1 = 10`, `x2 = 20`, runs `GOONEY_ADD x3,x1,x2`, then executes `ECALL`. A successful run prints the custom operation and ends with `x3 = 96 (0x60)` in the register dump.

## Try it in a custom slot

This example supports all four custom opcode slots. The opcode in the generated test image must match the connected slot.

For example, to try `custom-1`:

```bash
cp -r extensions/sample/gooney-example extensions/custom-1/gooney-example
python3 extensions/custom-1/gooney-example/test/gen_test.py --slot custom-1
cargo run -p gooney-tui -- connect custom-1
cargo run -p gooney-tui -- run extensions/custom-1/gooney-example/test/test_instruction
```

For `custom-0`, `custom-2`, or `custom-3`, use that slot name in both the copy destination, `--slot` argument, and `connect` command. The generator writes the binary next to itself by default. Pass `--output <path>` to choose another output file.

Expected output includes a line like:

```text
[gooney-example] GOONEY_ADD: x3 = 0xA + 0x14 + 0x42 = 0x60
```

The final CPU register dump should show `x03: 0x0000000000000060`. `ECALL` is Gooney's bare-metal runner halt convention in this workflow.

## What to change while learning

- Change the operation in `src/lib.rs` and update the expected result.
- Change the instruction fields or operands in `test/gen_test.py`.
- The sample uses `funct7 = 0` and `funct3 = 0`; other values return a trap so unsupported encodings are visible.
- Re-run `connect` after editing Rust code, then regenerate and run the binary.

`test_instruction.S` documents the default `custom-0` encoding. For another slot, use `gen_test.py --slot <slot>` to generate the matching opcode; the Python generator is the source of truth for that binary.

## Extension interface and scope

`gooney-core` dispatches custom opcode `0x0B`, `0x2B`, `0x5B`, or `0x7B` to slot 0, 1, 2, or 3. The handler receives the raw 32-bit instruction and mutable CPU state, then returns `ExecutionResult`. A normal instruction must advance `cpu.pc` by four bytes.

The current dynamic plugin hook uses Gooney's Rust function-pointer interface. Build the plugin with the same repository and Rust toolchain as the emulator. This is an educational in-process plugin interface, not a stable third-party binary ABI; only connect code you trust.

The sample demonstrates instruction decode, integer-register reads/writes, PC advancement, trap reporting, and visible output. It does not model memory-mapped hardware, privileged state, timing, pipelines, or HDL behavior.
