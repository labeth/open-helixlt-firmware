/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Fuzzer of the module loader, the resource store and the message parser on the build host
 * (docs/memory-safety.md "Fuzzing"). An input is a script of actions: images are built and damaged,
 * then sent as messages that may be lost, repeated or out of order while graphs come and go.
 */
#ifndef FUZZ_H
#define FUZZ_H

#include <stddef.h>
#include <stdint.h>
#include "block.h"

/* ---- the machine under the engine (arena.c with heap.c or bump.c, machine.c) ---- */

/* The fuzzer is built twice, with two kinds of memory for the engine's arenas:
 * - heap.c: each block is a heap block of its own, so that AddressSanitizer sees every access outside
 *   it. No two blocks ever have the same address;
 * - bump.c: engine/mem.c as it is, whose blocks lie next to each other, and whose addresses come again.
 *   AddressSanitizer sees an access to what was freed, not one to the neighbour.
 */
enum { RES_BANK = 3, N_ARENAS = 5 }; /* MEM_INT, MEM_EXT, MEM_LOOP, the two banks */

/* The blocks that the engine has (arena.c). */
#define BLOCKS_MAX 512u
int arena_full(void);
void arena_add(uint32_t *p, uint32_t words, uint32_t arena);
void arena_drop(uint32_t arena);
/* An arena had no room for a block; how often that has been so. */
void arena_refuse(void);
uint32_t arena_refusals(void);
/* The block handed out last. */
const uint32_t *arena_last(void);
uint32_t arena_last_words(void); /* its words, whatever block has the same address */

/* Every arena is empty, for the next script (heap.c, bump.c). */
void memory_forget(void);
/* A block has gone. */
void memory_release(void *p, uint32_t words);

/* The graph and its modules are gone. */
void machine_cleared(void);
/* The class of the node that the engine calls now, whose state is st (calls.c). */
const blk_class *class_called(const void *st);

/* ---- images (image.c) ---- */

#define IMAGE_MAX 0x10010u

typedef struct {
    uint32_t kind; /* RES_MODULE or RES_MODEL */
    uint32_t n;
    uint32_t w[IMAGE_MAX];
} image;

/* A whole and valid image whose sizes follow from the seed; `large`: they may be as large as the format
 * allows. */
void image_build(image *im, uint32_t seed, int large);
enum { PART_HEADER, PART_CODE, PART_DATA, PART_RELOCS, PART_IMPORTS, PART_CLASS, PART_ALL, N_PARTS };
/* Sets word `at` (modulo the size) of a part, or adds to it. */
void image_set(image *im, uint32_t part, uint32_t at, uint32_t value);
void image_move(image *im, uint32_t part, uint32_t at, uint32_t by);
/* Repairs the size and the checksum of a module (the engine asks for none in a model). */
void image_seal(image *im);
/* The checksum is that of the first n words only: right until the others come. */
void image_seal_first(image *im, uint32_t n);
/* Whether these words are a whole module with its right checksum. */
int image_is_whole(const uint32_t *w, uint32_t n);

/* ---- items of the neural amplifier (model.c) ---- */

/* A whole and valid item, its number of tensors from the seed. */
void model_build(image *im, uint32_t seed);
void model_part(const image *im, uint32_t part, uint32_t *first, uint32_t *size);

/* ---- scripts (script.c) ---- */

typedef struct {
    uint32_t kind, a, b, c;
} action;

#define SCRIPT_MAX 64u

typedef struct {
    uint32_t n;
    action act[SCRIPT_MAX];
} script;

enum {
    ACT_IMAGE,   /* image a from seed b; c 1: a large one */
    ACT_SET,     /* image a % 4, part a / 4: word b = c */
    ACT_MOVE,    /* image a % 4, part a / 4: word b += c */
    ACT_BEGIN,   /* RES_BEGIN of resource a: kind b, c - 1 words (0: those of image a % 4) */
    ACT_DATA,    /* RES_DATA of resource a from its image: offset b, c words */
    ACT_SEND,    /* resource a whole from image b; c: a piece that is lost, repeated or unsealed */
    ACT_MESSAGE, /* operation a with b operands made of c */
    ACT_ADD,     /* node of type c in slot a, between buffers made of b */
    ACT_STEP,    /* a steps of the check */
    ACT_BLOCK,   /* a audio blocks */
    ACT_FRAME,   /* a frame with b payload words, damaged at word c, straight into the link */
    ACT_MODEL,   /* image a is an item of the amplifier, from seed b */
    ACT_OPEN,    /* RES_BEGIN of resource a from its image; words b: whole, none, one, one too few, a
                  * whole bank, all there are; the checksum is that of all but its last c words */
    ACT_PART,    /* the next words of resource a: those of the checksum, then the others */
    ACT_END,     /* RES_END of resource a */
    N_ACTIONS
};

/* Runs a script on an engine that has just started. */
void script_run(const script *s);

/* How often a module found no room, in all scripts: for its code, its data, the state of a node. */
enum { NO_CODE, NO_DATA, NO_STATE, N_ROOMS };
extern unsigned long no_room[N_ROOMS];

/* ---- the fuzzer (main.c) ---- */

/* The engine broke a rule that no sanitizer knows. */
_Noreturn void fault(const char *what);

/* The next number of a generator (xorshift32; *state not 0). */
uint32_t next_random(uint32_t *state);

#endif
