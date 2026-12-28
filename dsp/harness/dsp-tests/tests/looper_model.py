#!/usr/bin/env python3
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""What the looper has to play, reckoned from the rules of docs/dsp-protocol.md section 6 and not from the
program: takes are kept apart as lists of frames and added up when they play, sample by sample.

usage: looper_model.py SCRIPT.json IN.f32 OUT.f32
SCRIPT: capacity (frames of one channel), fade, sweep (frames an undo clears in a block), block, dry, level,
count (say on stderr what the script held), steps: [[commands: [code, operand]...], blocks].
IN and OUT hold the two channels one after the other.
Commands come between blocks. What an end records is heard from the next block on.
"""

import array
import json
import sys

EMPTY, RECORD, PLAY, OVERDUB, STOP = range(5)


class Voice:
    """Something that plays: a place in half frames, a way, the takes it plays, a loudness in steps."""

    def __init__(self, place, speed, takes=None):
        self.place, self.takes, self.loud = place, takes, 0
        self.back, self.slow = speed
        self.last = [0.0, 0.0]

    def is_at(self, other):
        return (self.place, self.back, self.slow) == (other.place, other.back, other.slow)

    def move(self, length):
        """One sample on; true when that crosses the end of the loop."""
        way = (1 if self.slow else 2) * (-1 if self.back else 1)
        new = self.place + way
        self.place = new % (2 * length)
        return self.place != new


class Overdub:
    """The frames of one overdub, and where its recording is."""

    def __init__(self, length, ways):
        self.frames = [[0.0] * ways for _ in range(length)]
        self.count = 0
        self.fresh = None  # the frame written last, and what: the overdub itself does not hear it yet


class Looper:
    """The rules."""

    def __init__(self, script):
        self.fade, self.sweep, self.block = script["fade"], script["sweep"], script["block"]
        self.capacity, self.level, self.dry = script["capacity"], script["level"], script["dry"]
        self.asked_ways, self.ways, self.state = 2, 2, EMPTY
        self.first, self.dubs, self.length = [], [], 0
        self.back = self.slow = self.once = False
        self.main, self.old, self.place = None, None, 0
        self.stopped_in_block = False
        self.asked = None  # a command that waits
        self.leaving, self.rest, self.rest_left = None, [0.0, 0.0], 0
        self.can_undo, self.clearing, self.waits = False, 0, False
        self.dub_end = None  # voice, overdub: an overdub that fades out
        self.take_end = None  # the next frame of the loop's start to mix with the input
        self.later = []  # what the ends record: heard from the next block on
        self.short_takes, self.within = 0, 0  # takes shorter than a fade, commands while one lasts
        self.in_block = False

    # -- the commands

    def start_place(self):
        return 2 * (self.length - 1) if self.back else 0

    def let_go(self):
        """What plays fades out; what comes next begins with a fade in."""
        if self.main and self.main.loud > 0:
            leaving, self.old, self.place = self.old, self.main, self.main.place
            self.leave(leaving)
        self.main = None

    def leave(self, voice):
        """Two fade out: the older one gives way, within a block at the end of it."""
        if self.in_block:
            self.leaving = voice
            return
        self.push_out(voice)
        if self.dub_end and not self.dub_end[0].is_at(self.old):
            self.old = self.push_out(self.old)  # a block reads one place beside that of the loop

    def push_out(self, voice):
        """A fade gives way to another one: the value it has left off at goes to 0."""
        if not voice:
            return
        w = self.rest_left / self.fade
        self.rest = [a * w + b for a, b in zip(self.rest, voice.last, strict=True)]
        self.rest_left = self.fade

    def start(self, place):
        self.main = Voice(place, (self.back, self.slow), self.dubs)

    def end_take(self):
        self.length = len(self.first)
        self.short_takes += 0 < self.length < self.fade
        if self.length == 0:
            self.state = EMPTY
            return
        self.state = PLAY
        self.take_end = 0
        self.start(0)

    def end_dub(self):
        if self.state != OVERDUB:
            return
        dub = self.dubs[-1]
        dub.fresh = None
        voice = Voice(self.main.place, (self.main.back, self.main.slow))
        voice.loud = min(dub.count, self.fade)
        self.dub_end = (voice, dub) if voice.loud else None

    def want_dub(self):
        if self.clearing or self.dub_end:
            self.waits = True
        else:
            self.start_dub()

    def start_dub(self):
        self.waits = self.once = False
        self.can_undo = True
        self.state = OVERDUB
        self.dubs.append(Overdub(self.length, self.ways))
        if not self.main:
            self.start(self.place)

    def record(self):
        if self.state == EMPTY:
            if self.old:
                self.push_out(self.old)  # its frames are written over
                self.old = None
            self.first, self.dubs, self.length, self.ways = [], [], 0, self.asked_ways
            self.once = self.can_undo = False
            self.state = RECORD
        elif self.state == RECORD:
            self.end_take()
        elif self.state != OVERDUB:
            self.want_dub()

    def overdub(self):
        if self.state == RECORD:
            self.end_take()
        if self.length and self.state != OVERDUB:
            self.want_dub()

    def play(self, once=False):
        if self.state == RECORD and not once:
            self.end_take()
        if not self.length:
            return
        self.end_dub()
        if once:
            self.let_go()
        if not self.main:
            self.start(self.start_place())
        self.once, self.waits, self.state = once, False, PLAY

    def jump(self):
        self.play(once=True)

    def stop(self):
        if self.state == RECORD:
            self.end_take()
        self.end_dub()
        if self.main:
            self.place = self.main.place
        self.let_go()
        self.waits = False
        self.state = STOP if self.length else EMPTY

    def undo(self):
        if not self.can_undo or self.clearing:
            return
        dub = self.dubs[-1]
        place = self.main.place if self.main else self.place
        plays = self.main is not None
        self.dub_end = None
        self.let_go()
        if self.old:
            self.old.takes = self.dubs
        self.dubs = self.dubs[:-1]
        if plays:
            self.start(place)
        self.can_undo = False
        self.clearing = max(1, -(-min(dub.count, self.length) // self.sweep))
        if self.state == OVERDUB:
            self.state = PLAY

    def clear(self):
        self.dub_end = self.take_end = self.asked = None
        self.let_go()
        self.dubs, self.length, self.place, self.clearing = [], 0, 0, 0
        self.can_undo = self.waits = False
        self.state = EMPTY

    def reverse(self, on):
        if self.state != OVERDUB:
            self.back = bool(on)

    def half_speed(self, on):
        self.slow = bool(on)
        if self.main and not self.slow:
            self.main.place -= self.main.place % 2

    def channels(self, number):
        self.asked_ways = number

    def mixes_start(self):
        return self.take_end is not None and self.take_end < min(self.fade, self.length)

    def obey_late(self):
        """PLAY, STOP and ONCE wait while the start of the loop is mixed: 4 ms at most."""
        if self.asked and not self.mixes_start():
            code, self.asked = self.asked, None
            self.obey(code, 0)

    def command(self, code, operand):
        self.obey_late()
        if code in (3, 4, 9) and self.mixes_start():
            self.asked = code
        else:
            self.obey(code, operand)

    def obey(self, code, operand):
        self.within += bool(self.old or self.dub_end or self.rest_left)
        buttons = {1: self.record, 2: self.overdub, 3: self.play, 4: self.stop, 5: self.undo, 6: self.clear, 9: self.jump}
        switches = {7: self.reverse, 8: self.half_speed, 10: self.channels}
        if code in buttons:
            buttons[code]()
        else:
            switches[code](operand)
        if self.main:
            self.main.back, self.main.slow = self.back, self.slow

    # -- the sound

    def frame(self, voice, frame, way):
        return self.sounds[frame][way] + sum(d.frames[frame][way] for d in voice.takes)

    def heard(self, voice):
        """Between two frames the line between them."""
        low = voice.place // 2
        ways = [way if self.ways == 2 else 0 for way in range(2)]
        if voice.place % 2 == 0:
            return [self.frame(voice, low, way) for way in ways]
        high = (low + 1) % self.length_of_first
        out = [(self.frame(voice, low, way) + self.frame(voice, high, way)) / 2 for way in ways]
        fresh = self.dubs[-1].fresh if voice is self.main and self.state == OVERDUB else None
        if fresh:  # it has just passed that one: the input is heard from the next time round on
            out = [v - fresh[way] / 2 for v, way in zip(out, ways, strict=True)]
        return out

    def write_dub(self, x):
        dub = self.dubs[-1]
        if self.main.place % 2 == 0:
            gain = min(dub.count, self.fade) / self.fade if self.fade else 1.0
            dub.fresh = [x[way] * gain for way in range(self.ways)]
            for way, v in enumerate(dub.fresh):
                dub.frames[self.main.place // 2][way] += v
            dub.count += 1

    def write_dub_end(self, x):
        voice, dub = self.dub_end
        if voice.place % 2 == 0:
            gain = voice.loud / self.fade
            for way in range(self.ways):
                self.later.append((dub.frames, voice.place // 2, way, 1.0, x[way] * gain))
            dub.count += 1
            voice.loud -= 1
        voice.move(self.length)
        if voice.loud == 0:
            self.dub_end = None

    def write_take_end(self, x):
        span = min(self.fade, self.length)
        if self.take_end >= span:
            self.take_end = None
            return
        w = self.take_end / span
        for way in range(self.ways):
            self.later.append((self.first, self.take_end, way, w, x[way] * (1 - w)))
        self.take_end += 1

    def loop_sample(self, x):
        out = self.heard(self.main)
        loud = self.main.loud / self.fade if self.fade else 1.0
        self.main.loud = min(self.main.loud + 1, self.fade)
        self.main.last = [v * loud * self.level for v in out]
        out = self.main.last
        if self.state == OVERDUB:
            self.write_dub(x)
        if self.main.move(self.length) and self.once:
            self.let_go()
            self.place = self.start_place()
            self.state = STOP
            self.stopped_in_block = True
        return out

    def sample(self, x):
        if self.state == RECORD:
            self.first.append(list(x[: self.ways]))
            if len(self.first) == self.capacity // self.ways:
                self.end_take()
            return [0.0, 0.0]
        if self.take_end is not None:
            self.write_take_end(x)
        end_was = self.dub_end
        out = self.loop_sample(x) if self.main else [0.0, 0.0]
        if end_was:
            self.write_dub_end(x)
        return out

    def fading(self, voice):
        """The next sample of a voice that fades out."""
        voice.last = [v * self.level * voice.loud / self.fade for v in self.heard(voice)]
        voice.loud -= 1
        voice.move(self.length_of_first)
        return voice.last

    def rest_sample(self):
        if not self.rest_left:
            return [0.0, 0.0]
        out = [v * self.rest_left / self.fade for v in self.rest]
        self.rest_left -= 1
        return out

    def before_block(self):
        self.obey_late()
        if self.clearing and not self.old:
            self.clearing -= 1
        if self.waits and not self.clearing and not self.dub_end:
            self.start_dub()

    def old_sample(self, voice):
        """What fades out plays the loop as it is before the block."""
        return self.fading(voice) if voice and voice.loud else [0.0, 0.0]

    def loop_and_input(self, x, old_was):
        self.length_of_first = len(self.first)
        starts = self.old if self.old is not old_was else None  # stopped in this block, before this sample
        out = self.sample(x)
        return [a + b for a, b in zip(out, self.old_sample(starts), strict=True)]

    def write_later(self):
        for frames, frame, way, keep, add in self.later:
            frames[frame][way] = frames[frame][way] * keep + add
        self.later = []

    def after_block(self):
        self.write_later()
        self.leaving = self.push_out(self.leaving)
        if self.old and not self.old.loud:
            self.old = None
        if self.stopped_in_block and self.dub_end:
            self.old = self.push_out(self.old)
        self.in_block = self.stopped_in_block = False

    def one_block(self, xs):
        self.before_block()
        self.in_block = True
        self.sounds, self.length_of_first = self.first, len(self.first)
        old_was, outs = self.old, []
        for x in xs:
            parts = [[v * self.dry for v in x], self.rest_sample(), self.old_sample(old_was)]
            outs.append([sum(way) for way in zip(*parts, strict=True)])
        if old_was and not old_was.loud:
            self.old = None
        for i, x in enumerate(xs):
            outs[i] = [a + b for a, b in zip(outs[i], self.loop_and_input(x, old_was), strict=True)]
        self.after_block()
        return outs


def main():
    script_file, in_file, out_file = sys.argv[1:]
    with open(script_file, encoding="utf-8") as f:
        script = json.load(f)
    sound = array.array("f")
    with open(in_file, "rb") as f:
        sound.frombytes(f.read())
    half = len(sound) // 2
    looper, outs, at = Looper(script), [], 0
    for commands, blocks in script["steps"]:
        for code, operand in commands:
            looper.command(code, operand)
        for _ in range(blocks):
            to = at + looper.block
            outs += looper.one_block(list(zip(sound[at:to], sound[half + at : half + to], strict=True)))
            at = to
    if script["count"]:
        print(f"{looper.short_takes} takes below a fade, {looper.within} commands within one", file=sys.stderr)
    result = array.array("f", [o[0] for o in outs] + [o[1] for o in outs])
    with open(out_file, "wb") as f:
        f.write(result.tobytes())


if __name__ == "__main__":
    main()
