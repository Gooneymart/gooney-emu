#!/usr/bin/env python3
"""Generate the GOONEY_ADD sample image for a selected custom opcode slot."""

import argparse
import struct
from pathlib import Path


CUSTOM_OPCODE = {
    "custom-0": 0x0B,
    "custom-1": 0x2B,
    "custom-2": 0x5B,
    "custom-3": 0x7B,
}

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument(
    "--slot",
    choices=CUSTOM_OPCODE,
    default="custom-0",
    help="custom opcode slot used by the test instruction (default: custom-0)",
)
parser.add_argument(
    "--output",
    type=Path,
    default=Path(__file__).resolve().with_name("test_instruction"),
    help="output raw binary path (default: next to this script)",
)
args = parser.parse_args()

# ADDI x1,x0,10; ADDI x2,x0,20; GOONEY_ADD x3,x1,x2; ECALL.
# The custom instruction uses funct7=0, rs2=x2, rs1=x1, funct3=0, rd=x3.
custom_instruction = 0x0020_8180 | CUSTOM_OPCODE[args.slot]
instructions = [
    0x00A0_0093,
    0x0140_0113,
    custom_instruction,
    0x0000_0073,
]

args.output.parent.mkdir(parents=True, exist_ok=True)
with args.output.open("wb") as binary:
    for instruction in instructions:
        binary.write(struct.pack("<I", instruction))

print(f"Generated {args.slot} GOONEY_ADD image: {args.output}")
print("Expected result: x3 = 10 + 20 + 0x42 = 96 (0x60)")
