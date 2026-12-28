/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later
 * Small float math library for the engine (libsharc-rt has no libm). Same source on the SHARC and
 * on the build host, so the simulator tests compare like with like. Accuracy: about 1e-6
 * relative for exp2/log2/sin on their working ranges, enough for coefficients and waveshaping.
 * Polynomials: truncated Taylor/atanh series (standard results, e.g. Abramowitz & Stegun 4.1.27,
 * 4.3.65); the tanh rational is the [7/6] Pade approximant of tanh's continued fraction.
 */
#ifndef DMATH_H
#define DMATH_H

#include <stdint.h>

#define DM_PI      3.14159265358979f
#define DM_2PI     6.28318530717959f
#define DM_LN2     0.693147180559945f

typedef union { float f; uint32_t u; int32_t i; } dm_bits;

/* The small helpers: inline, a call in a loop body keeps it from becoming a hardware loop. */
/* TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003 */
static inline int32_t dm_ifloor(float x)
{
    int32_t i = (int32_t)x;
    if ((float)i > x)
        i--;
    return i;
}
/* TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003 */
static inline float dm_floor(float x) { return (float)dm_ifloor(x); }
/* TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003 */
static inline float dm_fabs(float x) { return x < 0.0f ? -x : x; }
/* TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003 */
static inline float dm_min(float a, float b) { return a < b ? a : b; }
/* TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003 */
static inline uint32_t dm_umin(uint32_t a, uint32_t b) { return a < b ? a : b; }
/* TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003 */
static inline uint32_t dm_umax(uint32_t a, uint32_t b) { return a > b ? a : b; }
/* TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003 */
static inline float dm_max(float a, float b) { return a > b ? a : b; }
/* TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003 */
static inline float dm_clamp(float x, float lo, float hi) { return x < lo ? lo : (x > hi ? hi : x); }
/* 1 for a finite x (0 for NaN and +-Inf: x * 0 is NaN for both, +-0 otherwise) */
/* TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003 */
static inline int dm_finite(float x) { return x * 0.0f == 0.0f; }

float dm_exp2(float x);
float dm_log2(float x);
float dm_exp(float x);
float dm_db2lin(float db);
float dm_sin(float x);
float dm_cos(float x);
float dm_sqrt(float x);

#endif
