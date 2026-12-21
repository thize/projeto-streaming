#!/bin/bash
set -eu
exec python3 "$(dirname "$0")/build-core.py" "$@"
