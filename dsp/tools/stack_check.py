#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""The most stack that the engine takes around a call into a sound (run by build.sh).

The sounds have `stack_words` (limits.toml of open-helixlt-sounds) of the stack, the engine what is left, less
a reserve of 256 words. This reads frames, pushes and calls from the assembly of the image, and adds the
deepest path from main to a call into a sound and the deepest interrupt on top of it (interrupts do not
nest). It fails if they take more than LIMIT words, or if it cannot follow a call.

A call through a pointer reaches the functions of the tables in TARGETS. A function in a table that is not
there, or a call through a pointer that is not, is an error, so a new callback does not stay unnoticed.

usage: stack_check.py ASSEMBLY...
"""

import re
import sys
from pathlib import Path

LIMIT = 192
SOUND = "the sound"
BLOCKS = ("blocks-guard", "blocks-looper", "blocks-metronome", "blocks-mixer", "blocks-tuner")
# the calls through a pointer: of the functions of a file, or of one function; the files whose tables
# hold what they call, and whether that may be a sound
TARGETS = {
    "engine-call": (BLOCKS, True),
    "_run_operation": (("engine-proto",), False),
    "_run_model": (("nam-nam",), False),
    "__sharc_dispatch": (("engine-hw_main",), False),
}
# the functions that sounds import: soundc counts them with the sound that calls them
IMPORTS = "imports"
CALL = re.compile(r"\b(?:CJUMP|CALL) (_\w+)( \(DB\))?;")
TAIL = re.compile(r"\bJUMP (_\w+)( \(DB\))?;")
POINTER = re.compile(r"\b(?:CJUMP|JUMP|CALL) \(M13, I13\)( \(DB\))?;")


class Function:
    """The words that it pushes, at most, and its calls: the callee and the words pushed by then."""

    # TRLC-LINKS: REQ-FW-320
    def __init__(self, file):
        self.file, self.words, self.most, self.calls = file, 0, 0, []

    # TRLC-LINKS: REQ-FW-320
    def stack(self, line):
        """A frame (MODIFY) or a push."""
        frame = re.search(r"MODIFY\(I7, (-?\d+)\)", line)
        if frame:
            self.words = max(0, self.words - int(frame[1]))
        elif re.search(r"\bDM\(I7, M7\) =", line):
            self.words += 1
        self.most = max(self.most, self.words)


# TRLC-LINKS: REQ-FW-320
def callee(line, names):
    """What a line calls and whether its two delay slots, with the pushes of a call, come after it."""
    for form in (CALL, TAIL):
        found = form.search(line)
        if found and (form is CALL or found[1] in names):
            return found[1], bool(found[2])
    found = POINTER.search(line)
    return (None, bool(found[1])) if found else None


# TRLC-LINKS: REQ-FW-320
def body(function, lines, names):
    """Follows the instructions of a function."""
    ahead = {}  # the calls whose delay slots are not over, by the line that ends them
    for at, line in enumerate(lines):
        function.stack(line)
        if at in ahead:
            function.calls.append((ahead.pop(at), function.words))
            function.words -= 2  # the callee takes the return address and the frame pointer off
        found = None if ahead else callee(line, names)
        if found and found[1]:
            ahead[at + 2] = found[0]
        elif found:
            function.calls.append((found[0], function.words))


# TRLC-LINKS: REQ-FW-320
def read(paths):
    """The functions of the image, and by file those whose addresses are taken."""
    texts = {Path(p).stem: re.sub(r"//.*", "", Path(p).read_text()) for p in paths}
    names = {n for t in texts.values() for n in re.findall(r"\.type\s+(\w+),\s*@function", t)}
    functions, taken = {}, {}
    for file, text in texts.items():
        parts = re.split(r"^(\w+):", text, flags=re.M)
        for name in names.intersection(parts[1::2]):
            functions[name] = Function(file)
            lines = parts[parts.index(name) + 1].split("\n")
            body(functions[name], [x for x in lines if ";" in x], names)
        addresses = re.findall(r"\.word (_\w+)|\b[RI]\d+ = (_\w+);", text)
        taken[file] = {a or b for a, b in addresses} & names
    return functions, taken


class Image:
    """The call graph."""

    # TRLC-LINKS: REQ-FW-320
    def __init__(self, paths):
        self.functions, self.taken = read(paths)
        self.known = {}

    # TRLC-LINKS: REQ-FW-320
    def pointers(self, name):
        """What the calls through a pointer of a function reach."""
        entry = TARGETS.get(name) or TARGETS.get(self.functions[name].file)
        if not entry:
            sys.exit(f"stack_check.py: {name} calls through a pointer: name its targets in TARGETS")
        files, sound = entry
        return {t for f in files for t in self.taken[f]} | ({SOUND} if sound else set())

    # TRLC-LINKS: REQ-FW-320
    def paths(self, name):
        """The words and the names of the calls of a function, one by one."""
        for target, words in self.functions[name].calls:
            for t in [target] if target else self.pointers(name):
                yield t, words

    # TRLC-LINKS: REQ-FW-320
    def search(self, name, end, above):
        """All that `deepest` chooses from for a function of the image."""
        if not end:
            yield self.functions[name].most, (name,)
        for target, words in self.paths(name):
            below = self.deepest(target, end, (*above, name))
            if below:
                yield words + below[0], (name, *below[1])

    # TRLC-LINKS: REQ-FW-320
    def deepest(self, name, end=None, above=()):
        """The deepest path from a function: words and names; with `end`, to there, or None."""
        if name in above:
            sys.exit(f"stack_check.py: {name} calls itself")
        if name not in self.functions:  # a sound, or a function of the assembly without a frame
            return (0, (name,)) if end in (None, name) else None
        if (name, end) not in self.known:
            self.known[name, end] = max(self.search(name, end, above), default=None)
        return self.known[name, end]


# TRLC-LINKS: REQ-FW-320
def unnamed(image):
    """Tables with functions that no entry of TARGETS reaches."""
    files = {f for entry in TARGETS.values() for f in entry[0]} | {IMPORTS}
    return sorted(f for f, names in image.taken.items() if names and f not in files)


# TRLC-LINKS: REQ-FW-320
def main():
    image = Image(sys.argv[1:])
    tables = unnamed(image)
    if tables:
        sys.exit(
            f"stack_check.py: functions in the tables of {', '.join(tables)}: name them in TARGETS"
        )
    words, path = image.deepest("_main", SOUND)
    vectors = [n for n, f in image.functions.items() if f.file.startswith("hw_") and n != "_start"]
    irq, irq_path = max(image.deepest(n) for n in vectors)
    irq += 1  # R0, which the vectors push before the dispatcher
    print(
        f"stack: {words} words to a sound ({' > '.join(path)}), {irq} for an interrupt ({' > '.join(irq_path)})"
    )
    if words + irq > LIMIT:
        sys.exit(f"stack_check.py: {words + irq} words around a sound, the limit is {LIMIT}")


if __name__ == "__main__":
    main()
