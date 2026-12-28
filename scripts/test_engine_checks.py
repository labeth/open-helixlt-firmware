# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""Tests of the verdicts of the engine's checks (dsp/tools): with figures made up here, each one passes exactly
at its limit and fails one step above it, and nothing passes that was not measured."""

import contextlib
import io
import struct
import sys
import tempfile
import unittest
from itertools import pairwise, product
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "dsp/tools"))
import arrive_check as arrive
import engine_cost as cost
import guard_check as guard
import module_check
import switch_check as switch
import times_check as times

DSPS = ("dsp1", "dsp2")
LOAD_WORDS = 20  # of a report with its id and length


# TRLC-LINKS: REQ-FW-217
def float_word(x):
    return int.from_bytes(struct.pack(">f", x), "big")


# TRLC-LINKS: REQ-FW-217
def load(at, dsp, **words):
    """The line of a load report: `w4=1` is word 4 of it, the others are 0."""
    row = [cost.LOAD, LOAD_WORDS - 2] + [0] * (LOAD_WORDS - 2)
    for name, value in words.items():
        row[int(name[1:])] = value
    return f"{at:.3f} {dsp} " + " ".join(f"{w:08x}" for w in row)


# TRLC-LINKS: REQ-FW-227
def meter(at, dsp, blocks):
    """The line of a sound that has waited so many blocks for a call of idle()."""
    return f"{at:.3f} {dsp} {cost.METERS:08x} 00000001 {float_word(blocks):08x}"


class Verdicts(unittest.TestCase):
    # TRLC-LINKS: REQ-FW-217
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.dir = Path(folder.name)
        told = contextlib.redirect_stdout(io.StringIO())
        told.__enter__()
        self.addCleanup(told.__exit__, None, None, None)

    # TRLC-LINKS: REQ-FW-217
    def log(self, lines):
        path = self.dir / "run.log"
        path.write_text("".join(f"{line}\n" for line in lines))
        return path


class EngineCost(Verdicts):
    # TRLC-LINKS: REQ-FW-217
    def test_a_figure_holds_up_to_its_limit(self):
        limit = cost.limit_of("tuner")
        self.assertTrue(cost.within("tuner", limit))
        self.assertFalse(cost.within("tuner", limit + 1))
        for nothing in (0, -1, float("nan"), float("inf")):
            with self.assertRaises(SystemExit):
                cost.within("tuner", nothing)

    # TRLC-LINKS: REQ-FW-218, REQ-FW-219
    def test_one_late_or_lost_thing_on_either_dsp_fails(self):
        # (their places in the report: report_load in dsp/engine/engine.c)
        self.assertEqual(set(cost.LATE.values()), {4, 7, 8, 11, 12, 13, 14})
        self.assertTrue(cost.in_time("run", self.log([load(1, d) for d in DSPS])))
        for word in cost.LATE.values():
            for late in DSPS:
                lines = [load(1, d, **{f"w{word}": int(d == late)}) for d in DSPS]
                self.assertFalse(cost.in_time("run", self.log(lines)), (word, late))

    # TRLC-LINKS: REQ-FW-217
    def test_a_log_without_the_reports_of_a_dsp_is_no_measurement(self):
        for lines in ([], [load(1, "dsp1")], [load(1, "dsp2")], [meter(1, d, 1) for d in DSPS]):
            with self.assertRaises(SystemExit):
                cost.by_dsp(self.log(lines))
        words = {"w3": float_word(50.0), "w17": 7, "w18": 8, "w19": 9}
        rows = cost.by_dsp(self.log([load(1, d, **words) for d in DSPS]))
        self.assertEqual(rows, {d: [(cost.limit_of("block") / 2, 7, 8, 9)] for d in DSPS})

    # TRLC-LINKS: REQ-FW-217
    def test_the_engine_holds_up_to_its_limits(self):
        room = 8 * 5000 + sum(map(cost.limit_of, ("tuner", "looper", "metronome")))
        most = {d: cost.limit_of(f"engine_{d}") for d in DSPS}

        # TRLC-LINKS: REQ-FW-217
        def holds(alone, crowd):
            runs = ({d: [(1, 1, 1, 1), (most[d] + more[d], 1, 1, 1)] for d in DSPS} for more in (alone, crowd))
            return cost.engine_holds(*runs, 5000)

        none, full = dict.fromkeys(DSPS, 0), dict.fromkeys(DSPS, room)
        self.assertTrue(holds(none, full))
        for d in DSPS:
            self.assertFalse(holds(none | {d: 1}, full), d)
            self.assertFalse(holds(none, full | {d: room + 1}), d)

    # TRLC-LINKS: REQ-FW-217
    def test_block_wait_and_margin_fit_into_a_period_to_the_cycle(self):
        period, full = cost.limit_of("block"), cost.limit_of("full")
        reserve = period - full
        for waits in ((9000, 1), (1, 9000)):
            self.assertTrue(cost.wait_holds(waits, period - 9000 - 700, 700))
            self.assertFalse(cost.wait_holds(waits, period - 9000 - 700 + 1, 700))
            self.assertFalse(cost.wait_holds(waits, period - 9000 - 700, 701))
        self.assertTrue(cost.wait_holds((reserve, 1), full, 0))
        self.assertFalse(cost.wait_holds((reserve + 1, 1), full - 1, 0), "longer than the reserve")
        for unmeasured in ((9000, 0), (0, 9000)):
            self.assertFalse(cost.wait_holds(unmeasured, 1, 0))

    # TRLC-LINKS: REQ-FW-217
    def test_the_margin_is_the_larger_spread_of_a_dsp(self):
        rows = [{"dsp1": [(a, 0), (1, 0)], "dsp2": [(b, 0)]} for a, b in ((100, 900), (107, 903), (103, 900))]
        self.assertEqual(cost.margin(rows), 7)
        calm = {d: [(10,), (20,)] for d in DSPS}
        self.assertEqual(cost.added({"dsp1": [(11,), (20,)], "dsp2": [(10,), (25,)]}, calm), 5)


class Scenes(unittest.TestCase):
    # TRLC-LINKS: REQ-FW-217
    def sent(self, name, dsp, what):
        """[(ms, slot, ...)] of the messages of a kind that a scene sends to the sounds of a DSP."""
        lines = [line.split() for line in cost.scene(name, Path("out")).splitlines()]
        found = [(float(t), *rest) for t, to, op, *rest in lines if (to, op) == (dsp, what)]
        return [m for m in found if int(m[1]) >= 20]

    # TRLC-LINKS: REQ-FW-217, REQ-FW-218
    def test_all_sounds_switch_their_trails_behind_the_controls_of_a_snapshot(self):
        for dsp, t in product("12", range(60, cost.END, 60)):
            switched, moved = ([m for m in self.sent("trails", dsp, what) if t <= m[0] < t + 60]
                               for what in ("bypass", "param"))
            mode = "trails" if t // 60 % 2 else "off"
            self.assertEqual([m[1:] for m in switched], [(str(20 + k), mode) for k in range(cost.COPIES)])
            self.assertEqual(len(moved), cost.CONTROLS * cost.COPIES)
            self.assertLess(max(m[0] for m in moved), switched[0][0])

    # TRLC-LINKS: REQ-FW-217
    def test_a_sound_goes_every_way_between_the_modes_of_a_bypass_settled_and_half_way(self):
        sent = [(t, mode) for t, slot, mode in self.sent("sound_trails", "1", "bypass") if slot == "20"]
        ways = {(old, new, later - t < 10) for (t, old), (later, new) in pairwise(sent)}
        modes = "off", "on", "trails"
        self.assertEqual(ways, {(a, b, half) for a in modes for b in modes if a != b for half in (True, False)})

    # TRLC-LINKS: REQ-FW-217
    def test_no_two_scenes_have_one_name_and_trails_have_the_limit_of_a_sound(self):
        self.assertFalse(cost.NODES.keys() & cost.STRESSED.keys())
        limit = cost.limit_of("sound")
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertTrue(cost.within("sound_trails", limit, "sound"))
            self.assertFalse(cost.within("sound_trails", limit + 1, "sound"))

    # TRLC-LINKS: REQ-FW-217
    def test_a_snapshot_runs_at_every_moment_with_and_without_trails(self):
        ran = {}
        with (
            mock.patch.object(cost, "fill", return_value=1),
            mock.patch.object(cost, "measure", lambda run, moment: ran.setdefault(run.name, moment)),
            contextlib.redirect_stdout(io.StringIO()),
        ):
            for share in (1, 2, 3):
                cost.stressed(Path("out"), (share, 3))
        for name in ("snapshot", "trails"):
            self.assertEqual([ran[f"{name}-{k}"] for k in range(12)], list(cost.MOMENTS))


class FullDsp(Verdicts):
    """The scene of a full DSP: a call in 16 blocks, 16 reports of each DSP, 40 ms without one."""

    # TRLC-LINKS: REQ-FW-227, REQ-FW-360
    def verdict(self, lines):
        log = self.log(sorted(lines, key=lambda line: float(line.split()[0])))
        return cost.full_holds(self.dir / "run", cost.by_dsp(log))

    # TRLC-LINKS: REQ-FW-227, REQ-FW-360
    def holds(self, times, wait=cost.WAIT, **words):
        first, second = [load(t, "dsp1") for t in times], [load(t, "dsp2", **words) for t in times]
        return self.verdict([*first, *second, meter(times[-1], "dsp2", wait)])

    # TRLC-LINKS: REQ-FW-227
    def test_a_sound_waits_sixteen_blocks_and_no_more(self):
        often = range(20, cost.END, 20)
        self.assertTrue(self.holds(often))
        self.assertFalse(self.holds(often, wait=cost.WAIT + 1))
        self.assertFalse(self.holds(often, w14=1), "a block was left out")

    # TRLC-LINKS: REQ-FW-227, REQ-FW-360
    def test_so_many_reports_and_no_fewer(self):
        least = cost.END // 20 - 4
        self.assertEqual(least, 16)
        times, fewer = ([20 + 25 * k for k in range(n)] for n in (least, least - 1))
        self.assertTrue(self.holds(times))
        self.assertLess(cost.END - fewer[-1], cost.QUIET, "it is the count that fails")
        self.assertFalse(self.holds(fewer))
        lines = [*(load(t, "dsp1") for t in times), *(load(t, "dsp2") for t in fewer)]
        self.assertFalse(self.verdict([*lines, meter(395, "dsp2", cost.WAIT)]), "one DSP sent them all")

    # TRLC-LINKS: REQ-FW-360
    def test_no_dsp_is_silent_for_longer_than_the_limit(self):
        end, quiet = cost.END, cost.QUIET
        often = list(range(10, end, 10))

        # TRLC-LINKS: REQ-FW-360
        def gap(a, b):
            return [t for t in often if not a < t < b]

        for a, b in ((0, quiet), (100, 100 + quiet), (end - quiet, end)):
            self.assertTrue(self.holds(gap(a, b)), (a, b))
        for told in ([t + 0.1 for t in gap(0, quiet)], gap(end - quiet - 10, end),
                     [t + 0.1 * (t > 100) for t in gap(100, 100 + quiet)]):
            self.assertFalse(self.holds(told))


class Guard(Verdicts):
    # TRLC-LINKS: REQ-FW-361
    def test_one_sample_over_the_ceiling_fails(self):
        step, n = 1 / module_check.FULL, 2 * guard.END * module_check.MS
        most = int(0.95 * module_check.FULL + 1) * step

        # TRLC-LINKS: REQ-FW-361
        def holds(top, back=guard.AMP, short=0):
            x = [back] * (n - short)
            x[n // 2] = top
            return guard.holds((2, 3), x, 0.95)

        self.assertTrue(holds(most) and holds(-most))
        self.assertFalse(holds(most + step) or holds(-most - step))
        self.assertFalse(holds(most, back=0.0), "silent afterwards")
        self.assertFalse(holds(most, short=3 * 2 * module_check.MS), "the recording ends early")

    # TRLC-LINKS: REQ-FW-361
    def test_an_output_without_the_guard_is_tried_in_every_place_and_never_passes_the_ceiling(self):
        step, n = 1 / module_check.FULL, 2 * guard.PLACES
        most = int(0.95 * module_check.FULL + 1) * step
        self.assertTrue(guard.clipped(8, [most, -most] * guard.PLACES, 0.95))
        for place in (0, 31, 32, 63):
            passes = [-most] * n
            passes[place] -= step
            self.assertFalse(guard.clipped(8, passes, 0.95), place)
            quiet = [most * (k % guard.PLACES != place) for k in range(n)]
            self.assertFalse(guard.clipped(8, quiet, 0.95), place)
        self.assertFalse(guard.clipped(8, [], 0.95))


class Changes(Verdicts):
    # TRLC-LINKS: REQ-FW-216
    def holds(self, gap=0.0, at=0.0, spare=switch.GRAPH):
        with mock.patch.object(switch, "play", return_value=([(1.0, 1.0), (at, gap)], spare)):
            return switch.changes_hold("a change", self.dir, "")

    # TRLC-LINKS: REQ-FW-216
    def test_a_change_holds_up_to_each_target(self):
        spare = switch.SPARE * switch.GRAPH
        self.assertTrue(self.holds(gap=switch.SILENCE, at=switch.SENT - switch.SILENCE, spare=spare))
        self.assertFalse(self.holds(gap=switch.SILENCE + 1 / module_check.MS))
        self.assertFalse(self.holds(at=switch.SENT + 1 / module_check.MS))
        self.assertFalse(self.holds(spare=spare - 1))

    # TRLC-LINKS: REQ-FW-216
    def test_the_longest_silence_is_measured_to_the_sample(self):
        y = [0.5] * 100 + [switch.QUIET] * 47 + [0.5] * 100 + [0.0] * 20 + [0.5]
        self.assertEqual(switch.silence(y), (99 / module_check.MS, 1.0))

    # TRLC-LINKS: REQ-FW-216
    def test_a_tone_that_does_not_come_back_is_silent_to_the_end(self):
        for y, want in (([0.5] * 48 + [0.0] * 480, 10), ([0.0] * 480 + [0.5] * 48, 10), ([0.0] * 480, 10)):
            self.assertAlmostEqual(switch.silence(y)[1], want, delta=0.1)

    # TRLC-LINKS: REQ-FW-216
    def test_every_change_has_to_be_played(self):
        # TRLC-LINKS: REQ-FW-216
        def told(lives=switch.CHANGES + 1, late=0, refused=0):
            line = "DSP {} graph live at block 9 (1.000 ms after t0), build done 40 blocks before\n"
            end = "DSP {}: load avg 1.0 % peak 2.0 % overruns {}, refused messages {}\n"
            return line.format(1) * lives + line.format(2) * 99 + end.format(1, late, refused) + end.format(2, 0, 0)

        self.assertEqual(switch.unlike_a_change(told()), "")
        for why in (told(lives=switch.CHANGES), told(late=1), told(refused=1)):
            self.assertTrue(switch.unlike_a_change(why))


class Arrival(Verdicts):
    # TRLC-LINKS: REQ-FW-219
    def test_a_change_comes_two_blocks_later_at_most(self):
        want = [[1000, 2000], [1500]]
        for late, good in ((arrive.LATEST, True), (arrive.LATEST + 1, False), (-32, True), (-33, False)):
            got = [[1000, 2000 + late], [1500 + min(late, 0)]]
            self.assertIs(arrive.soon_enough(arrive.later(got, want)), good, late)
        self.assertFalse(arrive.soon_enough(arrive.later([[1000], [1500]], want)), "one is missing")
        self.assertFalse(arrive.soon_enough(arrive.later([[], []], [[], []])), "nothing was compared")

    # TRLC-LINKS: REQ-FW-219
    def rendered(self, told):
        run = self.dir / "run"
        run.with_suffix(".log").write_text(f"1.0 dsp1 {arrive.ACK:x} 2 0 7 0\n")
        run.with_suffix(".wav").write_bytes(bytes(44 + 60))
        with mock.patch.object(module_check, "must", return_value=told):
            return arrive.render(run, "")

    # TRLC-LINKS: REQ-FW-219
    def test_frames_are_acknowledged_in_time_by_both(self):
        # TRLC-LINKS: REQ-FW-219
        def told(*ms):
            return "".join(f"{arrive.IN_TIME} frames acknowledged after {t} ms\n" for t in ms)

        self.assertEqual(self.rendered(told(1.0, arrive.ACKNOWLEDGED))[0], {"dsp1": [[7, 0]], "dsp2": []})
        for text in (told(1.0, 2.01), told(1.0) + arrive.IN_TIME, told(1.0, 1.0).replace("late 0", "late 1", 1)):
            with self.assertRaises(SystemExit):
                self.rendered(text)


class Times(Verdicts):
    # TRLC-LINKS: REQ-FW-218
    def test_forty_words_act_in_one_block_and_the_forty_first_a_block_later(self):
        # TRLC-LINKS: REQ-FW-218
        def holds(first=(8,), then=(1,), samples=times.BLOCK):
            crowd = [0] * 99 + [v for v in (*first, *then) for _ in range(samples if v in then else 99)]
            return times.words_of_a_block([v / 16 for v in crowd * (len(times.CHANGES) // 2) + [0]])

        self.assertTrue(holds())
        for wrong in ({"first": (7, 8)}, {"then": ()}, {"samples": times.BLOCK + 1}, {"samples": times.BLOCK - 1}):
            self.assertFalse(holds(**wrong), wrong)

    # TRLC-LINKS: REQ-FW-229
    def test_silence_comes_within_ten_blocks_and_stays(self):
        # TRLC-LINKS: REQ-FW-229
        def holds(after, rest=2 * times.SILENT, noise=0.0):
            sound = [[0.5] * times.BLOCK] * (5 + 1 + after)
            return times.falls_silent("DSP", [*sound, *[[0.0] * times.BLOCK] * rest, [noise]], 5)

        self.assertTrue(holds(0) and holds(times.SILENT))
        for why, *case in (("too late", times.SILENT + 1), ("a sound at the end", 3, 2 * times.SILENT, 0.1),
                           ("nobody looked for long enough", 3, 3)):
            self.assertFalse(holds(*case), why)
        self.assertFalse(times.falls_silent("DSP", [[0.0]] * 99, 5), "nothing was heard")

    # TRLC-LINKS: REQ-FW-229
    def test_one_missed_block_is_bridged_and_of_two_the_first(self):
        # TRLC-LINKS: REQ-FW-229
        def holds(one=(), two=(0.0,)):
            y = [k // times.BLOCK / 1e5 + 0.1 for k in range(times.END * module_check.MS)]
            at = times.ONE * module_check.MS
            y[at:at + 2 * times.BLOCK] = one or [y[at]] * 2 * times.BLOCK
            at = times.TWO * module_check.MS
            y[at:at + len(two)] = two
            return times.missed_blocks(y)

        self.assertTrue(holds())
        self.assertFalse(holds(two=()), "the second is bridged too")
        self.assertFalse(holds(one=[0.0] * 2 * times.BLOCK), "a gap")

    # TRLC-LINKS: REQ-FW-227
    def test_idle_work_begins_in_time_and_none_that_fits_is_left_out(self):
        latest, some = times.PERIOD - times.IDLE, (times.SLACK, times.SLACK + times.CALL)

        # TRLC-LINKS: REQ-FW-227
        def holds(*last, begin=latest, first=latest + 1):
            late = (first - 1, [(first, first + times.CALL)])
            good = (0, [some] * (times.SOUNDS - 1) + [(begin, begin + times.CALL)])
            return times.idle_work([good, late, *last, good])

        self.assertTrue(holds() and holds((latest - times.SLACK, [])))
        for why, case in (("a further call begins too late", {"begin": latest + 1}),
                          ("none came near the limit", {"begin": latest - times.SLACK}),
                          ("no block was so long that the first call came late", {"first": latest})):
            self.assertFalse(holds(**case), why)
        for why, *last in (("two late ones in a row", (latest, [(latest + 1, latest + 2)])),
                           ("one that fits was left out", (latest - times.SLACK - 1, [])),
                           ("two blocks without one", (latest, []), (latest, []))):
            self.assertFalse(holds(*last), why)

    # TRLC-LINKS: REQ-FW-218, REQ-FW-227
    def test_nothing_passes_that_was_not_measured(self):
        self.assertFalse(times.words_of_a_block([]))
        self.assertFalse(times.idle_work([]))


if __name__ == "__main__":
    unittest.main()
