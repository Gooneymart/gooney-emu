# gooney-tui

`gooney-tui` is Gooney-emu's command-line interface for running the software model and related development workflows. Commands are separate top-level entry points. In particular, `cosim` runs only the RTL/software lockstep flow; regression, HDL inspection, trace comparison, and other checks remain separate commands as they are implemented.

Run commands from the repository root:

```bash
cargo run -p gooney-tui -- <command> [options]
```

## Co-simulation

`cosim` runs one raw instruction image on both the Verilated HDL core and Gooney's RV64I software model. It compares valid WB retirement records in order and succeeds only after the configured exit sentinel retires. The cycle budget counts RTL clock cycles, not instructions.

```bash
cargo run -p gooney-tui -- cosim \
  --binary tests/imm_logic_cosim.bin \
  --steps 1000
```

The smoke image is generated outside this repository and ignored by Git. Obtain or regenerate it before running the example. Build the native bridge in the HDL repository first with `make sim_bridge`.

The current comparison checks retirement PC, instruction word, register-write enable, destination register, and writeback result. On a cosimulation failure, the runner persists the divergence, a full reference/RTL GPR and flags snapshot, and the per-cycle WB/MEM trace under `cosim-artifacts/`; set `GOONEY_COSIM_ARTIFACT_DIR` to choose another output directory. The bridge's `gooney_sim_get_gpr` readback is also used by the reset/fault snapshot checks. RTL exception causes are not yet part of the comparison. The RTL must fetch and decode the loaded instruction words for this to validate RV64I execution; a successful bridge build alone is not a cosimulation pass.

See [`../../hdl/COSIM.md`](../../hdl/COSIM.md) for the retirement contract, preload/reset requirements, current HDL gaps, and the staged pre-synthesis derisking plan.

## Seeded random cosimulation

`cosim-random` generates reproducible mixed RV64I/custom-0 streams and runs each through the existing Gooney/RTL lockstep checker. It defaults to 50 sequential seeds and 64 instructions per image; use `--seed`, `--count`, and `--len` to reproduce or resize a batch. Randomized data accesses use a zero-initialized region at `0x80001000`, separate from the preloaded firmware image, because Gooney's reference memory is unified while the current RTL testbench has separate instruction and data memories. `--fault-every N` injects a malformed custom-0 operation at every Nth seed and checks fault drain/recovery. The first failing seed stops the batch and saves `failing.bin` with the divergence, architectural snapshot, and cycle trace. `summary.json` records run metadata and coverage in `GOONEY_COSIM_ARTIFACT_DIR` (default `cosim-artifacts/`).

```bash
GOONEY_SIM_LIB_DIR=/path/to/obj_dir \
GOONEY_COSIM_ARTIFACT_DIR=cosim-artifacts/preflight-random \
cargo run -p gooney-tui -- cosim-random \
  --seed 1 --count 50 --len 64 --steps 2000
```

The bridge does not expose internal forwarding-select wires. Accordingly, GPR/flag forwarding counters are generated dependency opportunities; load-use stall counts are observed fetch-PC holds with external stall/redirect inputs inactive, not claims about hidden RTL signals.

## Firmware preflight

`preflight` validates the raw image format and runs its reachable path on the Gooney reference model until it finds the co-simulation exit store. It catches malformed images, unsupported instructions on the executed path, traps, early `ECALL`, and loops that do not reach the sentinel within the instruction budget. It does not launch RTL or check the Verilator toolchain.

```bash
cargo run -p gooney-tui -- preflight \
  --binary tests/imm_logic_cosim.bin
```

Use it before `cosim` to check that the image is valid for Gooney and follows the expected exit convention.

## Separate top-level commands

These commands remain independent from `cosim`:

| Command | Current purpose/status |
|---|---|
| `run <path>` | Run a binary or script through the software environment. |
| `preflight --binary <PATH>` | Validate a raw cosim image and confirm the software oracle reaches the exit store; no RTL is run. |
| `test` | Run `cargo test -p gooney-core`; software-model tests only, not HDL tests. |
| `fuzz --count <N>` | Not implemented; returns an error instead of claiming to run cases. |
| `cosim-random --seed S --count N --len L` | Run seeded mixed-instruction lockstep and write `summary.json`; stops at first mismatch. |
| `analyze --path <DIR>` | Scan for HDL source and filelist presence; does not compile or validate RTL behavior. |
| `diff <emu-trace> <rtl-trace>` | Not implemented; returns an error instead of claiming traces were compared. |
| `lint [extension]` | Check and build a custom extension workspace. |
| `connect [slot]` / `reset` | Connect or reset custom extension state. |
| `disasm <path>` | Disassemble a supported binary or instruction stream. |
| `x86-decode-test [--vector-file <PATH>]` | Run the existing custom decoder vector check. |
| `shell` | Start the interactive emulator shell. |

Use `--help` on the executable or a command for its current options:

```bash
cargo run -p gooney-tui -- --help
cargo run -p gooney-tui -- cosim --help
cargo run -p gooney-tui -- cosim-random --help
```

The broader command roadmap—including HDL toolchain preflight, regression manifests, normalized traces, coverage, reset checks, and suite-level reporting—is recorded in [`../../hdl/checklist.md`](../../hdl/checklist.md). Suite-level HDL workflows belong in `gooney-fpga`; they should remain separate from the direct `cosim` command.
