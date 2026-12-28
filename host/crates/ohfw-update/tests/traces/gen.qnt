// -*- mode: Bluespec; -*-
// SPDX-License-Identifier: GPL-3.0-or-later
// Trace generator for tests/quint_replay.rs: the update service's unit side (open-helixlt-sdk
// formal/update/update.qnt, `handle`) driven by an arbitrary host with power cuts, with the
// open rule of this firmware (only directly after an accepted select, twin rule checked again).
// Regenerate (from open-helixlt-sdk/formal, tools set
// up there) with many runs:
//   npx quint run --main unitReplay --max-steps 60 --max-samples 400 --n-traces 400 --mbt \
//     --out-itf DIR/T.itf.json ../../open-helixlt-firmware/host/crates/ohfw-update/tests/traces/gen.qnt
// and, as a random host seldom writes a whole partition, one run for each P of 0, 1 and 2 with
//   --max-samples 20000000 --invariant 'not(unit.hdr.get(P) == 2 and lastReq.cmd == 4 and lastReq.p == P)'
// A finish whose check fails is seldom too: take it from a run with --n-traces 1200.
//   python3 tools/itf-slim.py Ti.itf.json .../traces/unitNN.json unit mode
// Keep a few that show every reply of every command together: the test counts them.
module unitReplay {
  import update(NP = 3, C = 1, MAXCUTS = 3, MAXDROPS = 0, MAXBAD = 0, LOADER = 0,
                INVALID_FIRST = true, UNIT_TWIN_RULE = true, ADVERSARY = true, MAXREQ = 50,
                OPEN_TWIN_CHECK = true, WRITE_HOST = true).*
    from "../../../../../../open-helixlt-sdk/formal/update/update"
}
