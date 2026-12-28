/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Sound modules on the DSP (open-helixlt-sounds docs/sound-modules.md section 5): the check of an
 * image that arrives from the host, and its loading into the memory of the present graph.
 */
#ifndef MODULE_H
#define MODULE_H

#include "block.h"

/* Resource kind of a module (RES_IR and RES_MODEL are in block.h). */
#define RES_MODULE 4u

/* The version of block.h and imports.txt that modules are built for. */
#define MOD_ABI    1u

/* Node types from here on are 0x4000 + the resource id of a module. */
#define T_MODULE   0x4000u

/* The check of one image while it arrives. It knows the image by the id of its resource (not 0), never
 * by its address. The main loop makes the steps when no audio block is due, so that a block never
 * waits for more than one: begin, words (how many have been received so far), waits (some are not
 * checked yet), step (the next few; 0 when none are left), end (1: the image is whole and good; only
 * after the last step). */
void mod_check_begin(uint32_t id, const uint32_t *w, uint32_t words);
void mod_check_words(uint32_t id, uint32_t have);
/* The resource is gone: its check stops. */
void mod_check_forget(uint32_t id);
int mod_check_waits(void);
int mod_check_step(void);
int mod_check_end(uint32_t id);

/* The modules that are loaded within one graph, with those that no node uses any more: every node its own, and
 * 16 exchanged while it plays. The next one is refused, as when the code arena is full, until a new graph. */
#define MOD_LOADS_MAX 48u

/* A good image waits in memory that a sound can write over, and mod_load goes by its sizes and offsets. So
 * the sum of its words as they were checked (after mod_check_end) is kept, and formed again with
 * mod_sum before it is loaded: from sum 0, in one piece or several. */
uint32_t mod_check_sum(void);
uint32_t mod_sum(uint32_t sum, const uint32_t *w, uint32_t n);
/* Puts a checked image into the code arena and the block arena; 0: no room. The class it gives is the
 * engine's own copy, made before any code of the module runs: what a sound writes over the class in its
 * memory changes nothing for the engine. It stays as it is until mod_reset. (The table of parameters is not
 * copied: its place and length are safe, its numbers are the sound's.) */
const blk_class *mod_load(const uint32_t *w);
/* A new graph: the code arena is empty, and the classes are gone. */
void mod_reset(void);
/* Instructions of the code arena in use. */
uint32_t mod_code_used(void);

/* The machine (platform.c): the code arena as data words, its first instruction's address, the
 * end of a change to it, and the class that lies at w (0 on a computer: it has none). */
uint32_t *mod_code_data(void);
uint32_t mod_code_address(void);
void mod_code_changed(void);
int mod_class_at(const uint32_t *w, blk_class *to);

/* The addresses of the import table (crates/soundpack/abi/imports.txt), by id. */
extern const uint32_t mod_imports[];
extern const uint32_t mod_import_count;

#endif
