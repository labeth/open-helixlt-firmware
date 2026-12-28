#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-POLICY
"""Clippy lint ratchet.

Lints we want enforced but that main is not yet clean for live in `lint-ratchet.toml` with a
per-crate count of findings. This script runs clippy with those lints as warnings, counts the
findings per crate, and fails when a count rises above its baseline or a crate without a
baseline gets findings. When counts drop, that fails too, until `--update` has lowered the baselines
(it never raises them): a baseline that stays would let as many new findings in.
A lint whose baselines are all zero is ready to move into `[workspace.lints]` (or the crate's
own lint table) and out of the ratchet.

Usage: scripts/lint-ratchet.py [--update | --init LINT|all] [--config lint-ratchet.toml]
       scripts/lint-ratchet.py --allow-flags DIR   (the -A flags scripts/lint.sh passes to the gate)

A [[workspace]] may set `select` (cargo arguments choosing what to check; default
["--workspace", "--all-targets"]), e.g. one embedded package and its --target.
"""

import argparse
import collections
import json
import os
import subprocess
import sys
import tomllib


# TRLC-LINKS: REQ-FW-032
def compiler_message(line):
    """The message of a compiler-message line of cargo's JSON output, or None."""
    try:
        msg = json.loads(line)
    except json.JSONDecodeError:
        return None
    return msg if msg.get("reason") == "compiler-message" else None


# TRLC-LINKS: REQ-FW-032
def clippy_finding(line, lints, ids):
    """(lint, crate, file, line, column) of a ratcheted finding of this workspace, or None."""
    msg = compiler_message(line)
    if msg is None:
        return None
    diag = msg["message"]
    code = (diag.get("code") or {}).get("code")
    if code not in lints:
        return None
    span = next((s for s in diag.get("spans", []) if s.get("is_primary")), None)
    if span is None:
        return None
    crate = ids.get(msg["package_id"])
    if crate is None:  # a path dependency outside this workspace
        return None
    return (code, crate, span["file_name"], span["line_start"], span["column_start"])


# TRLC-LINKS: REQ-FW-032
def run_clippy(workspace, lints, select_ids):
    select, ids = select_ids
    cmd = ["cargo", "clippy", "--quiet", "--message-format=json", *select]
    cmd += ["--"]
    for lint in lints:
        cmd += ["-W", lint]
    proc = subprocess.run(cmd, cwd=workspace, stdout=subprocess.PIPE, text=True, check=False)
    if proc.returncode != 0:
        sys.exit(f"lint-ratchet: clippy failed in {workspace} (exit {proc.returncode})")
    seen = set()
    counts = collections.Counter()
    for line in proc.stdout.splitlines():
        key = clippy_finding(line, lints, ids)
        if key is None or key in seen:  # seen: the same finding in the lib and its test target
            continue
        seen.add(key)
        counts[key[:2]] += 1
    return counts


# TRLC-LINKS: REQ-FW-032
def members(workspace):
    out = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        cwd=workspace,
        stdout=subprocess.PIPE,
        text=True,
        check=True,
    ).stdout
    meta = json.loads(out)
    ids = set(meta["workspace_members"])
    return {p["id"]: p["name"] for p in meta["packages"] if p["id"] in ids}


# TRLC-LINKS: REQ-FW-032
def toml_str(s):
    return json.dumps(s)


# TRLC-LINKS: REQ-FW-032
def lint_lines(lint):
    lines = ["", "[[workspace.lint]]"]
    lines.append(f"name = {toml_str(lint['name'])}")
    lines.append(f"added = {toml_str(lint['added'])}")
    lines.append(f"reason = {toml_str(lint['reason'])}")
    lines.append("crates = [" + ", ".join(toml_str(c) for c in lint["crates"]) + "]")
    lines.append("[workspace.lint.baseline]")
    lines += [f"{toml_str(crate)} = {n}" for crate, n in sorted(lint.get("baseline", {}).items())]
    return lines


# TRLC-LINKS: REQ-FW-032
def write_config(path, cfg):
    lines = list(cfg.get("_header", []))
    for ws in cfg["workspace"]:
        lines.append("")
        lines.append("[[workspace]]")
        lines.append(f"path = {toml_str(ws['path'])}")
        if ws.get("select"):
            lines.append("select = [" + ", ".join(toml_str(a) for a in ws["select"]) + "]")
        for lint in ws.get("lint", []):
            lines += lint_lines(lint)
    with open(path, "w", encoding="utf-8") as f:
        f.write("\n".join(lines) + "\n")


# TRLC-LINKS: REQ-FW-032
def parse_args():
    ap = argparse.ArgumentParser()
    ap.add_argument("--config", default="lint-ratchet.toml")
    ap.add_argument("--update", action="store_true", help="lower baselines to the current counts")
    ap.add_argument(
        "--init",
        metavar="LINT",
        help="record the current counts of LINT (or of every lint: all) as its baseline",
    )
    ap.add_argument(
        "--allow-flags",
        metavar="DIR",
        help="print -A flags for the lints ratcheted in workspace DIR (for the -D warnings gate)",
    )
    return ap.parse_args()


# TRLC-LINKS: REQ-FW-032
def config_header(path):
    """The leading comment lines of the config (kept when it is rewritten)."""
    header = []
    with open(path, encoding="utf-8") as f:
        for line in f:
            if not (line.startswith("#") or not line.strip()):
                break
            header.append(line.rstrip("\n"))
    return [h for h in header if h.strip()]


# TRLC-LINKS: REQ-FW-032
def allow_flags(cfg, wdir):
    names = {
        lint["name"]
        for ws in cfg.get("workspace", [])
        if os.path.normpath(ws["path"]) == os.path.normpath(wdir)
        for lint in ws.get("lint", [])
    }
    return " ".join(f"-A {n}" for n in sorted(names))


class Run:
    """The run: its arguments, the workspace being checked and its counts, and what was found
    (a count above its baseline, a count below it)."""

    # TRLC-LINKS: REQ-FW-032
    def __init__(self, args, root):
        self.args, self.root = args, root
        self.ws, self.counts, self.all_crates = None, None, set()
        self.failed = False
        self.lowered = False


# TRLC-LINKS: REQ-FW-032
def compare_crate(lint, crate, run):
    base = lint["baseline"]
    n = run.counts.get((lint["name"], crate), 0)
    b = base.get(crate, 0)
    if run.args.init in (lint["name"], "all"):
        base[crate] = n
    elif n > b:
        print(f"FAIL {run.ws['path']}: {lint['name']} in {crate}: {n} (baseline {b})")
        run.failed = True
    elif n < b:
        print(f"down {run.ws['path']}: {lint['name']} in {crate}: {n} (baseline {b})")
        run.lowered = True
        if run.args.update:
            base[crate] = n


# TRLC-LINKS: REQ-FW-032
def compare(lint, run):
    """Compare one lint's counts in the workspace being checked with its baseline."""
    ws = run.ws
    scope = run.all_crates if lint["crates"] == ["*"] else set(lint["crates"])
    base = lint.setdefault("baseline", {})
    for crate in sorted(scope):
        compare_crate(lint, crate, run)
    for crate in [c for c, n in base.items() if n == 0 or c not in scope]:
        del base[crate]
    print_state(ws, lint)


# TRLC-LINKS: REQ-FW-032
def print_state(ws, lint):
    total = sum(lint["baseline"].values())
    state = "clean: move it to [workspace.lints]" if total == 0 else f"{total} left"
    where = ws["path"] + (" " + " ".join(ws["select"]) if ws.get("select") else "")
    print(f"     {where}: {lint['name']}: {state}")


# TRLC-LINKS: REQ-FW-032
def check_workspace(ws, run):
    wpath = os.path.join(run.root, ws["path"])
    lints = ws.get("lint", [])
    if not lints:
        return
    names = [lint["name"] for lint in lints]
    ids = members(wpath)
    run.ws, run.all_crates = ws, set(ids.values())
    select = ws.get("select", ["--workspace", "--all-targets"])
    run.counts = run_clippy(wpath, set(names), (select, ids))
    for lint in lints:
        compare(lint, run)


# TRLC-LINKS: REQ-FW-032
def finish(run):
    if run.lowered:
        print("Counts went down: run scripts/lint-ratchet.py --update and commit lint-ratchet.toml")
    if run.failed:
        print("A ratcheted lint has new findings: fix them (or allow one locally with a reason).")
    if run.failed or run.lowered:
        sys.exit(1)


# TRLC-LINKS: REQ-FW-032
def main():
    args = parse_args()
    root = os.path.dirname(os.path.abspath(args.config))
    with open(args.config, "rb") as f:
        cfg = tomllib.load(f)
    cfg["_header"] = config_header(args.config)

    if args.allow_flags is not None:
        print(allow_flags(cfg, args.allow_flags))
        return

    out = Run(args, root)
    for ws in cfg.get("workspace", []):
        check_workspace(ws, out)
    if args.update or args.init:
        write_config(args.config, cfg)
        out.lowered = False
    finish(out)


if __name__ == "__main__":
    main()
