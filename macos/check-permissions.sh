#!/bin/bash
# Run through LaunchServices so this checks the app, not the terminal.
set -euo pipefail
app="${1:-$HOME/Applications/Stream.app}"
test -d "$app"
codesign --verify --deep --strict "$app"
report=$(mktemp)
trap 'rm -f "$report"' EXIT
open -n -g --stdout "$report" "$app" --args --check-permissions
python3 - "$report" <<'PY'
import json, sys, time
from pathlib import Path
deadline = time.monotonic() + 12
while True:
    line = Path(sys.argv[1]).read_bytes()
    if line.endswith(b"\n"):
        report = json.loads(line)
        break
    if time.monotonic() >= deadline:
        raise SystemExit("A instância de verificação não respondeu.")
    time.sleep(.05)
if set(report) != {"screenCapture", "accessibility"} or not all(type(x) is bool for x in report.values()):
    raise SystemExit("Relatório de permissões inválido")
print(json.dumps(report, sort_keys=True))
PY
