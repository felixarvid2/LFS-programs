#!/bin/bash
# Run the calendar's #[test] functions, built with the Rattle compiler that toolchain.sh made:
#   ./test.sh [RATTLE]                the default is /usr/lib/rattle
# Run build.sh first.
set -euo pipefail
export LC_ALL=C
rattle=$(realpath "${1:-/usr/lib/rattle}")
cd "$(dirname "$0")"
libs="-lpangocairo-1.0 -lpango-1.0 -lgobject-2.0 -lcairo -lxkbcommon"
standard=(core os access heap global alloc std)

# run CRATE ROOT DEPENDENCY..: its tests, in a folder of their own
run() {
    local name=$1 root=$2 out=build/tests/$1 below=() objects=() crate
    mkdir -p "$out"
    for crate in "${standard[@]/#/$rattle/library/}" "${@:3}"; do
        below+=(--interface "$crate.interface" --codegen-interface "$crate.codegen-interface")
        objects+=("$crate.object")
    done
    step() {
        "$rattle/rattle" "$1" --library-crates core,os,access,heap,global,alloc,std \
            --crate-name "$2" --output "$out/$2.$1" "${@:3}"
    }
    step interface "$name" --tests "${below[@]}" "$root"
    step codegen-interface "$name" --tests "${below[@]}" "$root"
    step object "$name" --tests --baseline "${below[@]}" "$root"
    step object tests --baseline "${below[@]}" \
        --interface "$out/$name.interface" --codegen-interface "$out/$name.codegen-interface" tests.rt
    objects+=("$out/$name.object" "$out/tests.object")
    step imports tests "${objects[@]}"
    cp "$out/tests.imports" "$out/imports.o"
    cc -o "$out/image" "$out/imports.o" $libs
    step link tests --unproved --image "$out/image" "${objects[@]}"
    install -m 755 "$out/tests.link" "$out/tests"

    local passed=0 failed=0 test
    for test in $("$out/tests" | tr -d ' '); do
        if timeout 60 "$out/tests" "$test"; then
            passed=$((passed + 1))
        else
            echo "FAILED  $test"
            failed=$((failed + 1))
        fi
    done
    echo "$name: $passed passed, $failed failed"
    [ $failed = 0 ] && [ $passed != 0 ]
}

run dates dates/src/lib.rt
run ai_calendar ai-calendar/src/main.rt build/dates
