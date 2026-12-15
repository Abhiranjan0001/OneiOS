#!/usr/bin/env bash
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
required=16384
soft=$(ulimit -Sn)
hard=$(ulimit -Hn)

echo "ikernel host tests: RLIMIT_NOFILE soft=$soft hard=$hard"

if [[ "$soft" != unlimited ]] && (( soft < required )); then
    ulimit -Sn "$required" || {
        echo "ikernel host tests require soft RLIMIT_NOFILE >= $required" >&2
        exit 1
    }
fi

echo "ikernel host tests: effective RLIMIT_NOFILE=$(ulimit -Sn)"
exec cargo test --locked --manifest-path "$ROOT/Cargo.toml" "$@"
