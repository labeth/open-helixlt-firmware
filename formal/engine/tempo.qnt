// -*- mode: Bluespec; -*-
// SPDX-License-Identifier: GPL-3.0-or-later
// The DSP transport (dsp/engine/graph.c transport_set / transport_prepare / transport_advance;
// docs/dsp-protocol.md §7 "Tempo source"): step triggers, swing, and the sync correction.
//
// Claims of §7 checked here: while playing, a sync position within 2 steps is followed
// smoothly, worked off at up to 1/64 of the tempo, with no step skipped or played twice; a
// larger difference, or bit 1 (set position), is a jump.
//
// Abstractions: the exact integer arithmetic of the code with small numbers. U units a step
// (720 000 000 in the code), MBPM units a sample, BLOCK samples a block, and the correction
// limit span >> SHIFT (6 in the code; smaller here so that a correction is possible with small
// numbers). Swing is a fraction of a step in quarters. The trigger offsets inside a block are
// not modelled, only which steps trigger in which block, in order.
module tempo {
  const U: int
  const BLOCK: int
  const MBPMS: Set[int]   // tempi (units a sample) the host may set
  const SHIFT: int
  const MAXMSG: int
  const MAXBLOCKS: int
  // proposed: the swing offset of a step is fixed when the step starts (a step's trigger
  // cannot move across the position while it waits)
  const SWING_LATCH: bool

  var step: int
  var rem: int
  var mbpm: int
  var sw: int             // swing offset in units (current setting)
  var swStep: int         // the swing offset that applies to the current step (latched)
  var slew: int
  var nmsg: int
  var nblocks: int
  // ghosts
  var lastTrig: int       // last step triggered (-1 none)
  var jumped: bool        // a jump since the last trigger
  var badTrig: bool       // a step skipped or played twice without a jump
  var slewAtSync: int     // |slew| when it was last set

  pure def abs(x: int): int = if (x < 0) -x else x
  pure def clamp(x: int, lo: int, hi: int): int = if (x < lo) lo else if (x > hi) hi else x

  action init = all {
    step' = 0, rem' = 0, mbpm' = MBPMS.fold(0, (a, b) => if (b > a) b else a), sw' = 0,
    swStep' = 0, slew' = 0, nmsg' = 0, nblocks' = 0, lastTrig' = -1, jumped' = false,
    badTrig' = false, slewAtSync' = 0,
  }

  // swing offset of step s (odd steps later by swing)
  def swingOf(s: int, latched: bool): int =
    if (s % 2 == 0) 0 else if (SWING_LATCH and latched) swStep else sw

  // transport_prepare + the block + transport_advance
  action block = all {
    nblocks < MAXBLOCKS,
    val span0 = BLOCK * mbpm
    val lim = span0 / (2 ^ SHIFT)
    val adj = clamp(slew, -lim, lim)
    val span = span0 + adj
    val end = rem + span
    // k = 0: the current step's own (swung) start; k = 1: the next step's
    val b0 = swingOf(step, true)
    val b1 = U + swingOf(step + 1, false)
    val t0 = b0 >= rem and b0 < end
    val t1 = b1 >= rem and b1 < end
    val trigs = (if (t0) [step] else []).concat(if (t1) [step + 1] else [])
    val rem1 = rem + span
    val wraps = rem1 >= U
    all {
      rem' = if (wraps) rem1 - U else rem1,
      step' = if (wraps) step + 1 else step,
      swStep' = if (wraps) sw else swStep,
      slew' = slew - adj,
      lastTrig' = if (trigs.length() > 0) trigs[trigs.length() - 1] else lastTrig,
      jumped' = if (trigs.length() > 0) false else jumped,
      badTrig' = (badTrig or trigs.indices().exists(i => {
        val prev = if (i == 0) lastTrig else trigs[i - 1]
        trigs[i] != prev + 1 and not(jumped and i == 0)
      })),
      nblocks' = nblocks + 1,
    },
    mbpm' = mbpm, sw' = sw, nmsg' = nmsg, slewAtSync' = slewAtSync,
  }

  // TRANSPORT (playing): new tempo and swing; optionally a sync position (units from start).
  action transportWith(m: int, swq: int, sync: bool, setPos: bool, pos: int): bool = all {
    nmsg < MAXMSG,
    val err = pos - (step * U + rem)
    val jump = setPos or (sync and abs(err) > 2 * U)
    all {
      mbpm' = m, sw' = swq * U / 4,
      slew' = if (jump) 0 else if (sync) err else slew,
      slewAtSync' = if (sync and not(jump)) abs(err) else slewAtSync,
      step' = if (jump) pos / U else step,
      rem' = if (jump) pos % U else rem,
      swStep' = if (jump) swq * U / 4 else swStep,
      jumped' = (jumped or jump),
    },
    nmsg' = nmsg + 1,
    nblocks' = nblocks, lastTrig' = lastTrig, badTrig' = badTrig,
  }
  action transport = {
    nondet m = MBPMS.oneOf()
    nondet swq = 0.to(2).oneOf()
    nondet sync = Set(false, true).oneOf()
    nondet setPos = Set(false, true).oneOf()
    nondet d = (-3 * U).to(3 * U).oneOf()
    transportWith(m, swq, sync, setPos, clamp(step * U + rem + d, 0, 100 * U))
  }

  action step_ = any { block, transport }

  // ---- properties ----
  // No step is skipped or played twice except at a jump.
  val noSkipOrDouble = not(badTrig)
  // The correction is bounded: never more than the 2-step window, and it only shrinks
  // between syncs.
  val slewBounded = abs(slew) <= 2 * U and abs(slew) <= slewAtSync
  val positionOk = rem >= 0 and rem < U
  val safety = noSkipOrDouble and slewBounded and positionOk
}

// the code's rule, with small numbers: U = 24, blocks of 2 samples at 2 or 3 units a sample
module tempoCode {
  import tempo(U = 24, BLOCK = 2, MBPMS = Set(2, 3), SHIFT = 1, MAXMSG = 3, MAXBLOCKS = 30,
               SWING_LATCH = false).*
}
// the code's rule with swing held constant (the host never changes swing while playing)
module tempoConstSwing {
  import tempo(U = 24, BLOCK = 2, MBPMS = Set(2, 3), SHIFT = 1, MAXMSG = 3, MAXBLOCKS = 30,
               SWING_LATCH = false).*
}
module tempoSwingLatch {
  import tempo(U = 24, BLOCK = 2, MBPMS = Set(2, 3), SHIFT = 1, MAXMSG = 3, MAXBLOCKS = 30,
               SWING_LATCH = true).*
}
