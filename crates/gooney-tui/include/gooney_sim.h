/*
 * Generic Gooney simulation bridge ABI.
 *
 * Fixed-width integer types and C linkage are required. There are no structs
 * and no status return codes in ABI version 1. Boolean getters return 0 or 1.
 */
#ifndef GOONEY_SIM_H
#define GOONEY_SIM_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Initialize/reset the model. config may be NULL when unused. */
void gooney_sim_init(const char *config);
void gooney_sim_destroy(void);
/* Hold/release active-low reset and advance one clock cycle without changing inputs. */
void gooney_sim_set_reset(int reset_asserted);
void gooney_sim_tick(void);

/* Load one 32-bit instruction without normal execution or PC advancement. */
void gooney_sim_load_insn(uint32_t addr, uint32_t insn);

/* Advance exactly one full simulation cycle. */
void gooney_sim_step(int branch_taken, uint32_t target_pc, int stall, int flush);

/* Current fetch PC and valid WB retirement record. */
uint32_t gooney_sim_get_pc(void);
uint64_t gooney_sim_get_gpr(uint8_t reg_idx);
uint32_t gooney_sim_get_wb_pc(void);
uint32_t gooney_sim_get_wb_insn(void);
uint64_t gooney_sim_get_wb_result(void);
uint8_t gooney_sim_get_wb_rd(void);
int gooney_sim_get_wb_commit(void);
int gooney_sim_get_wb_illegal(void);
int gooney_sim_get_wb_reg_write(void);

/* Memory operation metadata for the WB instruction that is retiring. */
int gooney_sim_get_wb_mem_wen(void);
int gooney_sim_get_wb_mem_ren(void);
uint64_t gooney_sim_get_wb_mem_addr(void);
uint64_t gooney_sim_get_wb_mem_wdata(void);
uint8_t gooney_sim_get_wb_mem_wr_mask(void);
int gooney_sim_get_wb_exit_done(void);

/* Current architectural flags and live MEM bus observations. */
uint64_t gooney_sim_get_flags(void);
int gooney_sim_get_mem_ren(void);
int gooney_sim_get_mem_wen(void);
uint64_t gooney_sim_get_mem_addr(void);
uint64_t gooney_sim_get_mem_wdata(void);
uint64_t gooney_sim_get_mem_rdata(void);
int gooney_sim_get_extension_active(void);
int gooney_sim_get_sim_done(void);

#ifdef __cplusplus
}
#endif

#endif /* GOONEY_SIM_H */
