#!/usr/bin/env bash
set -euo pipefail

here=$(cd -- "$(dirname -- "$0")" && pwd)
build=$(mktemp -d /private/tmp/gpui-latency-check.XXXXXX)
trap 'rm -rf -- "$build"' EXIT

compile=(swiftc -warnings-as-errors -target "$(uname -m)-apple-macosx14.0"
    "$here/latency_core.swift" "$here/latency_window.swift")
"${compile[@]}" "$here/latency_tests.swift" -o "$build/latency-tests"
"$build/latency-tests"
"${compile[@]}" "$here/latency.swift" -o "$build/latency"
"$build/latency" --help | grep -F -- '--isolated-desktop'
if "$build/latency" /dev/null /dev/null prose-key 0,0,8,8 >"$build/stdout" 2>"$build/stderr"; then
    printf '%s\n' 'The runner accepted an invocation without desktop opt-in.' >&2
    exit 1
fi
grep -F 'Usage:' "$build/stderr" >/dev/null
test ! -s "$build/stdout"
