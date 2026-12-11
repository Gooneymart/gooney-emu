# Makefile for Cocotb + Verilator Co-simulation (Auto-generated)

TOPLEVEL_LANG ?= verilog
SIM ?= verilator

VERILOG_SOURCES ?= $(HDL_SOURCES)
TOPLEVEL ?= core_top
MODULE ?= test_crv

EXTRA_ARGS += --trace --timing --threads 4

include $(shell cocotb-config --makefiles)/Makefile.sim
