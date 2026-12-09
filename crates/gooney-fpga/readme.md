# gooney-fpga

`gooney-fpga` owns HDL toolchain checks and multi-case RTL validation. It uses `gooney-core` through the `gooney-tui` preflight/cosimulation commands as its software oracle. Run commands from the `gooney-emu` repository root:

```bash
cargo run -p gooney-fpga -- <command> [options]
```

## Preflight

Check the Veryl/Verilator toolchain, HDL project, bridge archives, and that `gooney-tui` links against the bridge:

```bash
cargo run -p gooney-fpga -- preflight \
  --hdl-project ../gooneymart_xzxt_hdl \
  --binary tests/imm_logic_cosim.bin
```

The default HDL project path is `../gooneymart_xzxt_hdl`. Use `--build-bridge` to run `make sim_bridge` before checking artifacts. `GOONEY_HDL_OBJ_DIR` can override the native archive directory. The optional image is checked with `gooney-tui preflight`; it is not run on RTL by this command.

## Co-simulation regression

Each case first passes the Gooney software-image preflight, then runs the direct RTL/software `cosim` command. A case passes only when cosim reaches its retired exit sentinel without divergence or timeout.

### Directory mode

For a quick suite, place raw `.bin` images in one directory:

```bash
cargo run -p gooney-fpga -- regression \
  --dir tests/cosim \
  --steps 1000
```

Directory mode scans only that directory's top level. `--steps` is the maximum RTL cycle count per image.

### Manifest mode

Use a CSV manifest when cases need their own cycle limits and tags. Paths are relative to the manifest file. CSV fields cannot contain commas or quotes. Blank lines and lines starting with `#` are ignored.

Header and example:

```csv
image,isa,initial_state,exit,tags,steps
../imm_logic_cosim.bin,RV64I,zeroed,sentinel,immediate-arithmetic,1000
```

Run it with:

```bash
cargo run -p gooney-fpga -- regression \
  --manifest tests/cosim/manifest.example.csv
```

Version 1 supports `RV64I`, a zeroed initial register/data-memory state, and the co-simulation exit sentinel. Unsupported manifest values fail before execution. The harness reports per-case results and exits nonzero if a preflight or cosim case fails.

The `zeroed` initial state is the declared case contract; the current regression does not independently prove the HDL register file reset state. Also, today each cosim pass checks only the retirement fields implemented by `gooney-tui`; general memory effects and RTL trap causes remain unchecked. The HDL must already execute the loaded raw instruction words correctly. Read [`../../hdl/COSIM.md`](../../hdl/COSIM.md) for the retirement contract and [`../../hdl/checklist.md`](../../hdl/checklist.md) for the pre-synthesis gates.

## Direct single-image commands

For one-off checks, use `gooney-tui` directly:

```bash
cargo run -p gooney-tui -- preflight --binary tests/imm_logic_cosim.bin
cargo run -p gooney-tui -- cosim \
  --binary tests/imm_logic_cosim.bin \
  --steps 1000
```

`preflight` checks the image and Gooney execution path. `cosim` compares retirement records from one RTL run against Gooney.

## Commands not implemented yet

These command names remain visible for workflow planning, but return an explicit error without claiming a pass or creating mock evidence:

| Command | Missing capability |
|---|---|
| `trace --firmware <PATH>` | Capture real RTL cycle or retirement records and write a trace. |
| `reset-test --cycles <N>` | Drive the RTL reset and check PC/pipeline state. |
| `crv` | Generate legal constrained-random programs, drive them into RTL, and compare outcomes. |
| `checklist` | Prints the checklist only; it does not run any validation. |

Coverage and a machine-readable pre-synthesis report are also future work. Do not count a missing test, build failure, divergence, or timeout as a pass.
