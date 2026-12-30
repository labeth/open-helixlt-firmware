#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
"""The simulator scenarios of host/tests/sim, divided among several computers (docs/ci.md).

    scripts/simtest_parts.py list N             the scenarios of each of N parts, with the expected minutes
    scripts/simtest_parts.py run K N OUT        build what part K needs and run it; its reports go to OUT
    scripts/simtest_parts.py check N OUT...     every scenario has passed in exactly one part

A scenario that starts from the eMMC image of another one is in the same part as that one. Those that need the
panel's own firmware are left out and named: it is in no repository.

`run` needs SOUNDC, SOUNDCONV, ENGINE_LDR and SHARC_TOOLCHAIN_BIN, and the siblings next to this repository;
SIMTEST_JOBS is the number of scenarios at a time (2).
"""

import os
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SIM = ROOT / "host/tests/sim"
SOUNDS = ROOT.parent / "open-sharc-sounds"
STUDIO = ROOT.parent / "open-sound-studio"
MODELS = {"nano": ("light-amp-nano", "NanoA"), "nano2": ("bass-amp-nano", "NanoB"), "feather": ("bass-amp-feather", "FeatherA")}
ROOMS = ("CabA", "CabB", "RoomA", "RoomB")
LIBRARY = ("amp/capture.c", "cab/ircab.c", "reverb/irverb.c", "drive/middle.dsp", "drive/tight.dsp", "dynamics/gate.dsp",
           "amp/touch.dsp", "amp/vocal.dsp", "amp/barking.dsp", "drive/attack.dsp")
# sounds that wait in the folder `upload` until a scenario uploads them (docs/host-testing.md)
UPLOADS = {"late", "gate"}
# files of strangers for the same folder, which the test of Sound Studio with this application has too
STRANGERS = ("wide.ohx", "clean_boost.ohx")
LICENCE = ("--licence", "GPL-3.0-or-later")


@dataclass
class Scenario:
    """What the lines `#!` of a scenario say about where and how long it runs."""

    name: str
    seconds: float = 0.0
    needs: set[str] = field(default_factory=set)
    engine: str | None = None
    after: str | None = None

    # TRLC-LINKS: REQ-FW-024
    def cost(self) -> float:
        """Expected seconds of processor: the start, and the simulated time, eight times that with both DSPs."""
        return 100 + 15 * self.seconds * (8 if "dsp" in self.needs else 1)


# TRLC-LINKS: REQ-FW-024
def read(name: str, text: str) -> Scenario:
    s = Scenario(name)
    for line in re.findall(r"^#! (.+)$", text, re.M):
        match line.split():
            case ["time", time]:
                s.seconds = float(time.removesuffix("s"))
            case ["needs", what, *engine]:
                s.needs.add(what)
                s.engine = engine[0] if engine else s.engine
            case ["emmc-from", other]:
                s.after = other
    return s


# TRLC-LINKS: REQ-FW-024
def scenarios(folder: Path = SIM) -> dict[str, Scenario]:
    """Every scenario that can run without the panel's own firmware."""
    found = {p.stem: read(p.stem, p.read_text()) for p in sorted(folder.glob("*.txt"))}
    return {n: s for n, s in found.items() if "panel" not in s.needs}


# TRLC-LINKS: REQ-FW-024
def first(found: dict[str, Scenario], name: str) -> str:
    """The scenario whose image this one starts from, over any number of steps; itself when there is none."""
    after = found[name].after
    return first(found, after) if after else name


# TRLC-LINKS: REQ-FW-024
def runs(found: dict[str, Scenario]) -> list[list[Scenario]]:
    """The scenarios that have to follow each other, the dearest group first."""
    groups: dict[str, list[Scenario]] = {n: [s] for n, s in found.items() if s.after is None}
    for name, s in found.items():
        if s.after is not None:
            groups[first(found, name)].append(s)
    return sorted(groups.values(), key=lambda g: (-cost(g), g[0].name))


# TRLC-LINKS: REQ-FW-024
def cost(group: list[Scenario]) -> float:
    return sum(s.cost() for s in group)


# TRLC-LINKS: REQ-FW-024
def divide(found: dict[str, Scenario], n: int) -> list[list[list[Scenario]]]:
    """N parts of about the same cost: each group goes to the part that has least so far."""
    parts: list[list[list[Scenario]]] = [[] for _ in range(n)]
    for group in runs(found):
        min(parts, key=lambda p: sum(map(cost, p))).append(group)
    if not all(parts):
        sys.exit(f"{len(found)} scenarios do not fill {n} parts")
    return parts


# TRLC-LINKS: REQ-FW-024
def call(*args: object) -> str:
    done = subprocess.run([str(a) for a in args], capture_output=True, text=True, check=False)
    if done.returncode:
        sys.exit(f"{' '.join(map(str, args))}\n{done.stdout}{done.stderr}")
    return done.stdout


# TRLC-LINKS: REQ-FW-024
def build_engines(names: set[str], out: Path) -> dict[str | None, Path]:
    """The engine, and those that misbehave; the name of such a one is in its path (ohfw-xtask, needs.rs)."""
    engines: dict[str | None, Path] = {None: Path(os.environ["ENGINE_LDR"])}
    for name in sorted(names):
        built = call("sh", ROOT / "dsp/harness/misbehave/build.sh", name).splitlines()[-1]
        engines[name] = Path(shutil.copy(built, out / f"engine-{name}.ldr"))
    return engines


# TRLC-LINKS: REQ-FW-024
def build_sounds(out: Path) -> None:
    """The modules, models and impulse responses that the scenarios play."""
    soundc, soundconv = os.environ["SOUNDC"], os.environ["SOUNDCONV"]
    for name, (model, title) in MODELS.items():
        source = SOUNDS / "crates/sound-bench/models" / f"{model}.nam"
        call(soundconv, "model", source, "-o", out / f"{name}.ohm", *LICENCE, "--name", title, "--title", title)
    waves = out.parent / "waves"
    waves.mkdir(exist_ok=True)
    call(sys.executable, SIM / "sounds/responses.py", waves)
    for name in ROOMS:
        options = ("--name", name, "--title", name, "--no-tail-trim", "--max-samples", 144000)
        call(soundconv, "ir", waves / f"{name}.wav", "-o", out / f"{name}.ohi", *LICENCE, *options)
    for source in (*(SOUNDS / "library" / f for f in LIBRARY), *sorted((SIM / "sounds").glob("*.c"))):
        folder = out / "upload" if source.stem in UPLOADS else out
        folder.mkdir(exist_ok=True)
        call(soundc, "build", source, "-o", folder / f"{source.stem}.ohx", "--experimental")
    for name in STRANGERS:
        # (named as its module, by which a scenario calls it)
        shutil.copy(STUDIO / "test/files" / name, out / "upload" / name.replace("_", "-"))


# TRLC-LINKS: REQ-FW-024
def xtask() -> Path:
    """The program that runs the scenarios, where cargo builds it."""
    return Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "host/target")) / "debug/ohfw-xtask"


# TRLC-LINKS: REQ-FW-024
def run_group(group: list[Scenario], engines: dict[str | None, Path], out: Path) -> bool:
    """Runs scenarios that follow each other, in a directory of their own; ohfw-xtask writes their report."""
    env = dict(os.environ, OHFW_OUT=str(out / group[0].name))
    options = []
    if any("dsp" in s.needs for s in group):
        options = ["--dsp", str(engines[group[0].engine])]
    if any("sounds" in s.needs for s in group):
        env["OHFW_SOUNDS"] = str(out / "sounds")
    command = [str(xtask()), "simtest", "--complete", *options, *(s.name for s in group)]
    done = subprocess.run(command, cwd=ROOT / "host", env=env, capture_output=True, text=True, check=False)
    print(f"{'passed' if done.returncode == 0 else 'FAILED'}: {', '.join(s.name for s in group)}", flush=True)
    if done.returncode:
        print(done.stdout + done.stderr, flush=True)
    return done.returncode == 0


# TRLC-LINKS: REQ-FW-024
def run(k: int, n: int, out: Path) -> bool:
    part = divide(scenarios(), n)[k - 1]
    everything = [s for group in part for s in group]
    out = out.resolve()
    sounds = out / "sounds"
    sounds.mkdir(parents=True, exist_ok=True)
    call("cargo", "build", "--locked", "-p", "ohfw-xtask", "--manifest-path", ROOT / "host/Cargo.toml")
    engines = build_engines({s.engine for s in everything if s.engine}, out)
    if any("sounds" in s.needs for s in everything):
        build_sounds(sounds)
    with ThreadPoolExecutor(int(os.environ.get("SIMTEST_JOBS", "2"))) as pool:
        return all(list(pool.map(lambda group: run_group(group, engines, out), part)))


# TRLC-LINKS: REQ-FW-024
def faults(expected: set[str], folders: list[Path], n: int) -> list[str]:
    """What speaks against a complete run in N parts, one folder of reports for each."""
    found = [f"{len(folders)} folders of reports, not {n}"] if len(folders) != n else []
    passed: list[str] = []
    for folder in folders:
        reports = sorted(folder.rglob("sim/report.txt"))
        if not reports:
            found.append(f"{folder}: no report")
        for report in reports:
            passed += re.findall(r"^(\S+): PASS ", report.read_text(), re.M)
    found += [f"{name}: passed in no part" for name in sorted(expected - set(passed))]
    found += [f"{name}: passed {passed.count(name)} times" for name in sorted(set(passed)) if passed.count(name) > 1]
    found += [f"{name}: is no scenario of this commit" for name in sorted(set(passed) - expected)]
    return found


# TRLC-LINKS: REQ-FW-024
def show(n: int) -> None:
    for k, part in enumerate(divide(scenarios(), n), 1):
        names = " ".join(s.name for group in part for s in group)
        print(f"{k}: {sum(map(cost, part)) / 60:.0f} min: {names}")


# TRLC-LINKS: REQ-FW-024
def main(args: list[str]) -> int:
    match args:
        case ["list", n]:
            show(int(n))
            return 0
        case ["run", k, n, out] if 1 <= int(k) <= int(n):
            return 0 if run(int(k), int(n), Path(out)) else 1
        case ["check", n, *folders]:
            expected = set(scenarios())
            found = faults(expected, [Path(f) for f in folders], int(n))
            print("\n".join(found) or f"all {len(expected)} scenarios have passed, each in one of {n} parts")
            return 1 if found else 0
        case _:
            print(__doc__, file=sys.stderr)
            return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
