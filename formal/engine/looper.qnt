// -*- mode: Bluespec; -*-
// SPDX-License-Identifier: GPL-3.0-or-later
// The looper block (dsp/blocks/looper.c; docs/dsp-protocol.md §6): an abstract model of its
// state machine and buffers, with symbolic audio, against the loop the user expects.
//
// Abstractions (docs/formal-verification.md in open-helixlt-sdk):
// - Audio is symbolic: a sample is the set of (take, pass) pairs mixed into it; a sum of
//   disjoint parts is a union. The input of take t on pass p is (t, p).
// - Fades (REQ-FW-440, 441, 443) are not in the model: a fade changes how loud a part is, not
//   which takes a frame has. What an overdub or the first take still writes in the 192 frames
//   after its end is therefore not here either; tests/looper.rs compares it with looper_model.py.
// - A frame is one model step (`sample`); the position counts half frames, so half speed
//   (0.5 frames a sample) is exact. Mono; the level, dry path and reports are not modelled.
// - The undo sweep clears one frame per `sweep` step, interleaved freely with the samples (the
//   code sweeps UNDO_PER_BLOCK frames at each block start: a subset of these interleavings).
// - The reference: the loop as the user hears it: a first take, each overdub adding its take to
//   the frames it passed, UNDO restoring the loop as it was before the last overdub.
module looper {
  const CAP: int          // capacity in frames
  const MAXCMD: int       // commands in a run
  const MAXTAKE: int      // overdubs in a run
  // proposed: a first take that recorded no frame leaves the looper empty (the code makes
  // it a 1-frame loop of whatever frame 0 held before)
  const EMPTY_TAKE_FIX: bool
  // proposed: an overdub starts at the first frame it writes (at half speed the position can
  // be between frames: forward that is the next frame; the code takes the frame below)
  const OD_START_FIX: bool
  // samples per audio block: commands (EV_COMMAND) and the undo sweep happen only at block
  // starts (DSP_BLOCK = 32 in the engine; even, so at half speed a block moves 16 frames)
  const BLOCK: int

  pure val EMPTY = 0
  pure val RECORD = 1
  pure val PLAY = 2
  pure val OVERDUB = 3
  pure val STOP = 4

  // commands (EV_COMMAND, docs/dsp-protocol.md §6)
  pure val C_RECORD = 0
  pure val C_OVERDUB = 1
  pure val C_PLAY = 2
  pure val C_STOP = 3
  pure val C_UNDO = 4
  pure val C_CLEAR = 5
  pure val C_REV_ON = 6
  pure val C_REV_OFF = 7
  pure val C_HALF_ON = 8
  pure val C_HALF_OFF = 9

  type Snd = Set[(int, int)]
  pure val FRAMES = 0.to(CAP - 1)

  var base: int -> Snd
  var layer: int -> Snd
  var len: int
  var h: int              // position in half frames (pos = h / 2)
  var st: int
  var hasLayer: bool
  var rev: bool
  var half: bool
  var odStart: int
  var odRev: bool
  var odCount: int
  var zOn: bool
  var zDone: int
  var zCount: int
  var odPending: bool
  var take: int           // the current take (0 = the first take)
  var ncmd: int
  var phase: int          // samples since the block started
  // reference
  var ref: int -> Snd     // the loop the user expects, per frame
  var refBefore: int -> Snd  // the loop before the current / last overdub
  var refHasUndo: bool

  pure val NOTHING: int -> Snd = FRAMES.mapBy(_ => Set())

  // looper.c od_offset / undo_pending
  pure def odOffset(start: int, r: bool, l: int, k: int): int = {
    val d = if (r) start + l - k else k + l - start
    if (d >= l) d - l else d
  }
  def undoPending(k: int): bool = zOn and {
    val o = odOffset(odStart, odRev, len, k)
    o >= zDone and o < zCount
  }
  def audible(k: int): Snd = if (undoPending(k)) base.get(k) else base.get(k).union(layer.get(k))

  action init = all {
    base' = NOTHING, layer' = NOTHING, len' = 0, h' = 0, st' = EMPTY, hasLayer' = false,
    rev' = false, half' = false, odStart' = 0, odRev' = false, odCount' = 0, zOn' = false,
    zDone' = 0, zCount' = 0, odPending' = false, take' = 0, ncmd' = 0, phase' = 0,
    ref' = NOTHING, refBefore' = NOTHING, refHasUndo' = false,
  }

  // ---- commands (looper_event) ----
  // the parts of the state a command changes; everything else is kept
  type Cmd = { len: int, h: int, st: int, hasLayer: bool, rev: bool, half: bool,
               odStart: int, odRev: bool, odCount: int, zOn: bool, zDone: int, zCount: int,
               odPending: bool, take: int, ref: int -> Snd, refBefore: int -> Snd,
               refHasUndo: bool }
  def cur: Cmd = { len: len, h: h, st: st, hasLayer: hasLayer, rev: rev, half: half,
                   odStart: odStart, odRev: odRev, odCount: odCount, zOn: zOn, zDone: zDone,
                   zCount: zCount, odPending: odPending, take: take, ref: ref,
                   refBefore: refBefore, refHasUndo: refHasUndo }

  pure def endFirstTake(c: Cmd): Cmd =
    if (c.st == RECORD and c.len == 0)
      if (EMPTY_TAKE_FIX and c.h / 2 < 1) { ...c, st: EMPTY, h: 0 }
      else { ...c, len: if (c.h / 2 < 1) 1 else c.h / 2, h: 0 }
    else c

  pure def startOverdub(c: Cmd): Cmd = {
    val s = if (OD_START_FIX and not(c.rev) and c.h % 2 == 1) c.h / 2 + 1 else c.h / 2
    { ...c, odStart: if (s >= c.len) 0 else s, odRev: c.rev, odCount: 0, hasLayer: true,
      st: OVERDUB, take: c.take + 1, refBefore: c.ref, refHasUndo: true }
  }
  pure def requestOverdub(c: Cmd): Cmd = if (c.zOn) { ...c, odPending: true } else startOverdub(c)

  pure def command(c: Cmd, op: int): Cmd =
    if (op == C_RECORD)
      if (c.st == EMPTY) { ...c, len: 0, h: 0, hasLayer: false, zOn: false, st: RECORD, take: 0,
                           ref: NOTHING, refHasUndo: false }
      else if (c.st == RECORD) { val e = endFirstTake(c) { ...e, st: if (e.len > 0) PLAY else EMPTY } }
      else if (c.st != OVERDUB) requestOverdub(c)
      else c
    else if (op == C_OVERDUB) {
      val c1 = if (c.st == RECORD) { val e = endFirstTake(c) { ...e, st: if (e.len > 0) PLAY else EMPTY } } else c
      if (c1.len == 0 or c1.st == OVERDUB) c1 else requestOverdub(c1)
    }
    else if (op == C_PLAY) {
      val c1 = if (c.st == RECORD) endFirstTake(c) else c
      if (c1.len == 0) c1
      else { ...c1, h: if (c1.st == STOP) (if (c1.rev) 2 * (c1.len - 1) else 0) else c1.h,
             odPending: false, st: PLAY }
    }
    else if (op == C_STOP) {
      val c1 = if (c.st == RECORD) endFirstTake(c) else c
      { ...c1, odPending: false, st: if (c1.len > 0) STOP else EMPTY }
    }
    else if (op == C_UNDO)
      if (c.hasLayer and not(c.zOn))
        { ...c, zOn: true, zDone: 0, zCount: if (c.odCount < c.len) c.odCount else c.len,
          hasLayer: false, st: if (c.st == OVERDUB) PLAY else c.st,
          ref: if (c.refHasUndo) c.refBefore else c.ref, refHasUndo: false }
      else c
    else if (op == C_CLEAR)
      { ...c, len: 0, h: 0, hasLayer: false, zOn: false, odPending: false, st: EMPTY,
        ref: NOTHING, refHasUndo: false }
    else if (op == C_REV_ON or op == C_REV_OFF)
      if (c.st != OVERDUB) { ...c, rev: op == C_REV_ON } else c
    else { ...c, half: op == C_HALF_ON }

  action commandWith(op: int): bool = all {
    ncmd < MAXCMD, phase == 0,
    // the take counter bounds the run: no new overdub beyond MAXTAKE
    op != C_RECORD and op != C_OVERDUB or take < MAXTAKE,
    val c = command(cur, op)
    all {
      len' = c.len, h' = c.h, st' = c.st, hasLayer' = c.hasLayer, rev' = c.rev, half' = c.half,
      odStart' = c.odStart, odRev' = c.odRev, odCount' = c.odCount, zOn' = c.zOn,
      zDone' = c.zDone, zCount' = c.zCount, odPending' = c.odPending, take' = c.take,
      ref' = c.ref, refBefore' = c.refBefore, refHasUndo' = c.refHasUndo,
    },
    ncmd' = ncmd + 1, base' = base, layer' = layer, phase' = phase,
  }
  action command_ = { nondet op = 0.to(9).oneOf() commandWith(op) }

  // ---- one sample (looper_proc inner loop) ----
  action idleSample = all {
    not(st == RECORD or ((st == PLAY or st == OVERDUB) and len > 0)),
    phase' = (phase + 1) % BLOCK,
    base' = base, layer' = layer, len' = len, h' = h, st' = st, hasLayer' = hasLayer,
    rev' = rev, half' = half, odStart' = odStart, odRev' = odRev, odCount' = odCount,
    zOn' = zOn, zDone' = zDone, zCount' = zCount, odPending' = odPending, take' = take,
    ncmd' = ncmd, ref' = ref, refBefore' = refBefore, refHasUndo' = refHasUndo,
  }

  action sample = all {
    st == RECORD or ((st == PLAY or st == OVERDUB) and len > 0),
    phase' = (phase + 1) % BLOCK,
    if (st == RECORD) {
      val k = h / 2
      if (k < CAP) all {
        base' = base.set(k, Set((0, 0))), layer' = layer.set(k, Set()),
        ref' = ref.set(k, Set((0, 0))),
        h' = h + 2, len' = len, st' = st, odCount' = odCount,
      } else all {
        // buffer full: the take ends and plays
        len' = h / 2, h' = 0, st' = PLAY,
        base' = base, layer' = layer, ref' = ref, odCount' = odCount,
      }
    } else {
      val k = h / 2
      val write = st == OVERDUB and h % 2 == 0
      val pass = odCount / len
      val x = (take, pass)
      val step = if (half) 1 else 2
      val h1 = if (rev) h - step else h + step
      all {
        base' = if (write and odCount < len) base.set(k, base.get(k).union(layer.get(k))) else base,
        layer' = if (not(write)) layer
                 else if (odCount < len) layer.set(k, Set(x))
                 else layer.set(k, layer.get(k).union(Set(x))),
        ref' = if (write) ref.set(k, ref.get(k).union(Set(x))) else ref,
        odCount' = if (write) odCount + 1 else odCount,
        h' = if (h1 < 0) h1 + 2 * len else if (h1 >= 2 * len) h1 - 2 * len else h1,
        len' = len, st' = st,
      }
    },
    hasLayer' = hasLayer, rev' = rev, half' = half, odStart' = odStart, odRev' = odRev,
    zOn' = zOn, zDone' = zDone, zCount' = zCount, odPending' = odPending, take' = take,
    ncmd' = ncmd, refBefore' = refBefore, refHasUndo' = refHasUndo,
  }

  // ---- the undo sweep (undo_sweep), one frame ----
  action sweep = all {
    zOn, phase == 0,
    val k0 = if (odRev) odStart + len - zDone else odStart + zDone
    val k = k0 % len
    val clears = zDone < zCount
    val done = zDone + 1 >= zCount
    val c = if (done and odPending) startOverdub({ ...cur, zOn: false, odPending: false })
            else { ...cur, zOn: not(done), zDone: zDone + 1 }
    all {
      layer' = if (clears) layer.set(k, Set()) else layer,
      zOn' = c.zOn, zDone' = c.zDone, odPending' = c.odPending,
      odStart' = c.odStart, odRev' = c.odRev, odCount' = c.odCount, hasLayer' = c.hasLayer,
      st' = c.st, take' = c.take, refBefore' = c.refBefore, refHasUndo' = c.refHasUndo,
    },
    base' = base, len' = len, h' = h, rev' = rev, half' = half, zCount' = zCount, ncmd' = ncmd,
    ref' = ref, phase' = phase,
  }

  action step = any { command_, sample, idleSample, sweep }

  // ---- properties ----
  // What plays is the loop the user expects, at every frame and every instant (also during
  // the undo sweep and across folds).
  val audibleIsExpected = (st == PLAY or st == OVERDUB or st == STOP) implies
    0.to(len - 1).forall(k => audible(k) == ref.get(k))
  // The sweep only runs over the undone overdub: frames it clears are not heard meanwhile.
  val positionInLoop = len == 0 or (h >= 0 and h < 2 * len)
  val safety = audibleIsExpected and positionInLoop
}

// the code as it is, with blocks of 2 samples (even, as the engine's 32)
module looperCode {
  import looper(CAP = 3, MAXCMD = 6, MAXTAKE = 2, EMPTY_TAKE_FIX = false, OD_START_FIX = false,
                BLOCK = 2).*
}
// only the empty-take fix: what remains with even blocks
module looperEmptyTakeFix {
  import looper(CAP = 3, MAXCMD = 6, MAXTAKE = 2, EMPTY_TAKE_FIX = true, OD_START_FIX = false,
                BLOCK = 2).*
}
// with an odd block size the overdub start is a frame off at half speed (latent with 32)
module looperOddBlock {
  import looper(CAP = 3, MAXCMD = 6, MAXTAKE = 2, EMPTY_TAKE_FIX = true, OD_START_FIX = false,
                BLOCK = 1).*
}
// both proposed fixes, any block size
module looperFixed {
  import looper(CAP = 3, MAXCMD = 6, MAXTAKE = 2, EMPTY_TAKE_FIX = true, OD_START_FIX = true,
                BLOCK = 1).*
}
