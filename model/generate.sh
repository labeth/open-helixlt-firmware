#!/usr/bin/env bash
# Validate the engineering model and regenerate model/generated/ (AsciiDoc, decisions, views, trace matrix).
# Needs the engineering-model-go CLIs (engdoc, engview, engtrace; the version is EMG_COMMIT in
# .github/workflows/ci.yml) on PATH or in ~/.local/bin, and a workspace file that maps the sibling models to their
# checkouts: ENGMOD_WORK, or one found above this checkout (open-helixlt scripts/workspace.sh writes it).
set -euo pipefail
cd "$(dirname "$0")/.."
PATH="$PATH:$HOME/.local/bin"   # CLIs already on PATH (CI: go install) come first
out=model/generated
mkdir -p "$out"
# engdoc is the validation gate: any error at tier product fails here. The code root is this checkout.
engdoc --model model/engmod.yml --code-root "$PWD" --out "$out/ARCHITECTURE.adoc" --decisions-out "$out/DECISIONS.adoc"
engtrace --model model/engmod.yml --code-root "$PWD" --out "$out/TRACE-MATRIX.json"
rm -rf "$out/views"
engview --model model/engmod.yml --out-dir "$out/views"
echo "model OK; generated into $out"
