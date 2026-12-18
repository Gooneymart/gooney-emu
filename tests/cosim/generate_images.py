#!/usr/bin/env python3
"""Generate raw RV64I images for Gooney/RTL lockstep."""

from pathlib import Path
import struct


OUT = Path(__file__).resolve().parent


def i_type(opcode: int, rd: int, funct3: int, rs1: int, imm: int) -> int:
    return (
        ((imm & 0xFFF) << 20)
        | ((rs1 & 0x1F) << 15)
        | ((funct3 & 0x7) << 12)
        | ((rd & 0x1F) << 7)
        | opcode
    )


def s_type(funct3: int, rs1: int, rs2: int, imm: int) -> int:
    imm &= 0xFFF
    return (
        (((imm >> 5) & 0x7F) << 25)
        | ((rs2 & 0x1F) << 20)
        | ((rs1 & 0x1F) << 15)
        | ((funct3 & 0x7) << 12)
        | ((imm & 0x1F) << 7)
        | 0x23
    )


def addi(rd: int, rs1: int, imm: int) -> int:
    return i_type(0x13, rd, 0, rs1, imm)


def slli(rd: int, rs1: int, shamt: int) -> int:
    return i_type(0x13, rd, 1, rs1, shamt)


def lui(rd: int, imm20: int) -> int:
    return ((imm20 & 0xFFFFF) << 12) | ((rd & 0x1F) << 7) | 0x37


def load(rd: int, rs1: int, offset: int, funct3: int) -> int:
    return i_type(0x03, rd, funct3, rs1, offset)


def store(rs2: int, rs1: int, offset: int, funct3: int) -> int:
    return s_type(funct3, rs1, rs2, offset)


def custom0(funct3: int, rd: int = 0, rs1: int = 0, rs2: int = 0, subop: int = 0) -> int:
    funct7 = (subop & 0x1F) << 2
    return (
        (funct7 << 25)
        | ((rs2 & 0x1F) << 20)
        | ((rs1 & 0x1F) << 15)
        | ((funct3 & 0x7) << 12)
        | ((rd & 0x1F) << 7)
        | 0x0B
    )


def base_address(code: list[int]) -> None:
    # 128 << 24 + 0x100 = 0x80000100, zero-extended in RV64.
    code.extend((addi(1, 0, 128), slli(1, 1, 24), addi(1, 1, 0x100)))


def exit_sentinel(code: list[int]) -> None:
    code.extend((lui(20, 0x10000), slli(20, 20, 4), addi(20, 20, -128), store(0, 20, 0, 3)))


def write_image(name: str, code: list[int]) -> None:
    OUT.joinpath(name).write_bytes(b"".join(struct.pack("<I", word) for word in code))
    print(f"wrote {OUT / name}: {len(code)} instructions")


def load_store_hazards() -> list[int]:
    code: list[int] = []
    base_address(code)

    # SB/LB/LBU, including sign extension of 0x80.
    code.extend((addi(2, 0, 0x80), store(2, 1, 0, 0), load(3, 1, 0, 0), load(4, 1, 0, 4)))

    # SH/LH/LHU, including sign extension of 0x8001.
    code.extend((addi(5, 0, 1), slli(5, 5, 15), addi(5, 5, 1)))
    code.extend((store(5, 1, 8, 1), load(6, 1, 8, 1), load(7, 1, 8, 5)))

    # SW/LW/LWU, including sign extension of 0x80000001.
    code.extend((addi(8, 0, 1), slli(8, 8, 31), addi(8, 8, 1)))
    code.extend((store(8, 1, 16, 2), load(9, 1, 16, 2), load(10, 1, 16, 6)))

    # SD/LD and an immediate dependent on the loaded value (load-use hazard).
    code.extend((store(8, 1, 24, 3), load(12, 1, 24, 3), addi(13, 12, 1)))
    code.extend((store(13, 1, 32, 3), load(14, 1, 32, 3)))

    # Back-to-back ALU forwarding and forwarding into store data.
    code.extend((addi(15, 0, 40), addi(16, 15, 2), store(16, 1, 40, 3), load(17, 1, 40, 3)))

    exit_sentinel(code)
    return code


def auipc_op_forwarding() -> list[int]:
    # Straight-line AUIPC/OP coverage. Run with `cosim --retirements 8`.
    return [
        0x00001097,  # auipc x1, 0x1 -> 0x80001000
        0x01000113,  # addi x2, x0, 16
        0x002081B3,  # add x3, x1, x2 -> 0x80001010
        0x40218233,  # sub x4, x3, x2 -> 0x80001000
        0x002242B3,  # xor x5, x4, x2 -> 0x80001010
        0x00229313,  # slli x6, x5, 2 -> 0x0000000200004040
        0x003123B3,  # slt x7, x2, x3 -> 1
        0x0021B433,  # sltu x8, x3, x2 -> 0
    ]


def doubleword_roundtrip() -> list[int]:
    code: list[int] = []
    base_address(code)
    code.extend((lui(2, 0x12345), addi(2, 2, 0x678), store(2, 1, 0, 3)))
    code.extend((load(3, 1, 0, 3),))
    exit_sentinel(code)
    return code


def load_use_dependency() -> list[int]:
    code: list[int] = []
    base_address(code)
    code.extend((lui(2, 0x12345), addi(2, 2, 0x678), store(2, 1, 0, 3)))
    code.extend((addi(5, 0, 7), load(3, 1, 0, 3), addi(4, 3, 1)))
    exit_sentinel(code)
    return code


def store_register_data() -> list[int]:
    code: list[int] = []
    base_address(code)
    code.extend((lui(2, 0x12345), addi(2, 2, 0x678)))
    # Let x2 reach the register file so store-data forwarding cannot mask a bad rs2 path.
    code.extend((addi(5, 0, 1), addi(6, 0, 2), store(2, 1, 8, 3)))
    code.extend((load(3, 1, 8, 3),))
    exit_sentinel(code)
    return code


def store_after_load_address() -> list[int]:
    code: list[int] = []
    base_address(code)
    code.extend((addi(2, 1, 8), store(0, 1, 0, 3), load(3, 1, 0, 3)))
    # The load is in WB while this store is in MEM; its address must remain x2.
    code.extend((store(0, 2, 0, 3),))
    exit_sentinel(code)
    return code


def lane_case(kind: str) -> list[int]:
    code: list[int] = []
    base_address(code)
    # Seed adjacent lanes with distinguishable bytes: 0x12345678.
    code.extend((lui(2, 0x12345), addi(2, 2, 0x678), store(2, 1, 0, 3)))

    if kind == "byte":
        code.extend((addi(3, 0, 0xAA), store(3, 1, 1, 0), load(4, 1, 0, 3)))
    elif kind == "half":
        code.extend((addi(3, 0, 0x7A), slli(3, 3, 8), addi(3, 3, 0xBC)))
        code.extend((store(3, 1, 2, 1), load(4, 1, 0, 3)))
    elif kind == "word":
        code.extend((addi(3, 0, 1), slli(3, 3, 31), addi(3, 3, 1)))
        code.extend((store(3, 1, 4, 2), load(4, 1, 0, 3)))
    else:
        raise ValueError(f"unknown lane test: {kind}")

    exit_sentinel(code)
    return code


def custom0_control_flow() -> list[int]:
    code = [
        addi(1, 0, 128),
        slli(1, 1, 24),
        addi(1, 1, 0x100),
        addi(2, 0, -128),
        store(2, 1, 0, 3),
        load(3, 1, 0, 3),
        addi(6, 0, 0),
        load(4, 1, 0, 3),
        addi(5, 4, 1),
        custom0(0, rs1=5, rs2=3),
    ]
    code.extend([0x00000013] * (16 - len(code)))
    code.extend(
        (
            addi(7, 0, 1),
            store(2, 1, 8, 3),
            load(8, 1, 8, 3),
            addi(9, 8, 1),
            custom0(0, rs1=7, subop=7),
            custom0(1, rd=10, subop=4),
            custom0(2, rd=11, rs1=3, rs2=1),
        )
    )
    code.extend([0x00000013] * (32 - len(code)))
    code.extend(
        (
            addi(11, 0, 2),
            0x00000013,
            load(16, 1, 16, 3),
            addi(17, 16, 1),
            store(11, 1, 16, 3),
            custom0(0, rs1=11, rs2=16),
            custom0(1, rd=18, subop=6),
            custom0(2, rd=19, rs1=3, rs2=2),
        )
    )
    code.extend([0x00000013] * (40 - len(code)))
    return code


def fault_recovery() -> list[int]:
    code: list[int] = []
    base_address(code)
    code.extend(
        (
            addi(2, 0, 0x55),
            custom0(0, rd=10, rs1=2, rs2=2, subop=14),
            addi(3, 0, 0x66),
            store(3, 1, 0, 3),
            addi(4, 0, 42),
        )
    )
    exit_sentinel(code)
    return code


def subword_offset_case(width: str, offset: int, store_first: bool) -> list[int]:
    code: list[int] = []
    base_address(code)
    code.extend((addi(2, 0, -128), store(2, 1, 0, 3), store(2, 1, 8, 3)))
    code.extend((lui(3, 0x12345), addi(3, 3, 0x678)))

    load_funct3 = {"byte": (0, 4), "half": (1, 5), "word": (2, 6)}[width]
    store_funct3 = {"byte": 0, "half": 1, "word": 2}[width]
    if store_first:
        code.append(store(3, 1, offset, store_funct3))
    code.extend(
        (
            load(4, 1, offset, load_funct3[0]),
            load(5, 1, offset, load_funct3[1]),
        )
    )
    if not store_first:
        code.append(store(3, 1, offset, store_funct3))
        code.extend(
            (
                load(6, 1, offset, load_funct3[0]),
                load(7, 1, offset, load_funct3[1]),
            )
        )

    exit_sentinel(code)
    return code


if __name__ == "__main__":
    write_image("auipc_op_fwd.bin", auipc_op_forwarding())
    write_image("load_store_hazards.bin", load_store_hazards())
    write_image("doubleword_roundtrip.bin", doubleword_roundtrip())
    write_image("load_use.bin", load_use_dependency())
    write_image("store_register_data.bin", store_register_data())
    write_image("store_after_load.bin", store_after_load_address())
    for lane in ("byte", "half", "word"):
        write_image(f"{lane}_lane.bin", lane_case(lane))
    write_image("custom0_control_flow.bin", custom0_control_flow())
    write_image("fault_recovery.bin", fault_recovery())
    # Keep cross-beat images for software fallback checks and the unsupported manifest.
    # The supported HDL manifest includes only accesses contained within one 64-bit beat.
    for width in ("byte", "half", "word"):
        for offset in range(8):
            write_image(
                f"mem_{width}_load_offset_{offset}.bin",
                subword_offset_case(width, offset, store_first=False),
            )
            write_image(
                f"mem_{width}_store_offset_{offset}.bin",
                subword_offset_case(width, offset, store_first=True),
            )
