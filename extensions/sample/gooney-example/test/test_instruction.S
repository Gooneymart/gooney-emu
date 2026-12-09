# Test program for gooney-example (GOONEY_ADD)
.global _start

_start:
    # Load test values into x1 and x2
    li x1, 10
    li x2, 20

    # Custom instruction: GOONEY_ADD x3, x1, x2 (CUSTOM-0 / opcode 0x0B)
    # Computes: x3 = 10 + 20 + 0x42 = 96 (0x60)
    .word 0x0020818b

    # Stop the software emulator and print the final register state
    ecall
