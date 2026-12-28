/* ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE */
/* SPDX-License-Identifier: GPL-3.0-or-later */
#include "dmath.h"

/* TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003 */
float dm_exp2(float x)
{
    int32_t i;
    float f, p;
    dm_bits b;
    if (x < -126.0f)
        return 0.0f;
    if (x > 127.0f)
        x = 127.0f;
    i = dm_ifloor(x);
    f = x - (float)i;
    /* 2^f = e^(f ln 2), Taylor to degree 6 on [0, 1): error < 2e-7 relative. */
    p = 1.0f + f * (0.693147181f + f * (0.240226507f + f * (0.0555041087f +
        f * (0.00961812911f + f * (0.00133335581f + f * 0.000154035304f)))));
    b.u = (uint32_t)(i + 127) << 23;
    return p * b.f;
}

/* TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003 */
float dm_log2(float x)
{
    dm_bits b;
    int32_t e;
    float m, t, t2;
    if (x <= 0.0f)
        return -127.0f;
    b.f = x;
    e = (int32_t)((b.u >> 23) & 0xFFu) - 127;
    b.u = (b.u & 0x007FFFFFu) | 0x3F800000u; /* m in [1, 2) */
    m = b.f;
    if (m > 1.41421356f) { /* centre the series on 1: m in [0.707, 1.414) */
        m = m * 0.5f;
        e++;
    }
    t = (m - 1.0f) / (m + 1.0f);
    t2 = t * t;
    /* ln m = 2 atanh t = 2 (t + t^3/3 + t^5/5 + t^7/7 + t^9/9), |t| < 0.172 */
    return (float)e + 2.88539008f * t * (1.0f + t2 * (0.333333333f + t2 * (0.2f +
        t2 * (0.142857143f + t2 * 0.111111111f))));
}

/* TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003 */
float dm_exp(float x) { return dm_exp2(x * 1.44269504f); }

/* TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003 */
float dm_db2lin(float db) { return dm_exp2(db * 0.166096405f); }

/* TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003 */
float dm_sin(float x)
{
    float k, x2;
    /* reduce to [-pi, pi] */
    k = dm_floor(x * 0.159154943f + 0.5f);
    x = x - k * DM_2PI;
    /* fold to [-pi/2, pi/2] */
    if (x > 1.57079633f)
        x = DM_PI - x;
    else if (x < -1.57079633f)
        x = -DM_PI - x;
    x2 = x * x;
    return x * (1.0f + x2 * (-0.166666667f + x2 * (0.00833333333f + x2 * (-0.000198412698f +
        x2 * (2.75573192e-6f + x2 * -2.50521084e-8f)))));
}

/* TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003 */
float dm_cos(float x) { return dm_sin(x + 1.57079633f); }

/* TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003 */
float dm_sqrt(float x)
{
    dm_bits b;
    float y;
    if (x <= 0.0f)
        return 0.0f;
    b.f = x;
    b.u = 0x5F3759DFu - (b.u >> 1); /* initial 1/sqrt(x) (Lomont 2003) */
    y = b.f;
    y = y * (1.5f - 0.5f * x * y * y);
    y = y * (1.5f - 0.5f * x * y * y);
    y = y * (1.5f - 0.5f * x * y * y);
    return x * y;
}
