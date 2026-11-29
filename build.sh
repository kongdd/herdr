#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"
export ZIG="${ZIG:-$(brew --prefix zig@0.16)/bin/zig}"
if [[ "$("$ZIG" version)" != "0.16.0" ]]; then
    echo "Zig 0.16.0 is required: $ZIG" >&2
    exit 1
fi

cargo build --release "$@"
