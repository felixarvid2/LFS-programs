#!/bin/bash
# Run the calendar's #[test] functions, built with the Rattle compiler that toolchain.sh made:
#   ./test.sh SOURCE [RATTLE]         SOURCE is a clone of github.com/anthropics/rattle, for its harness
#
# Each test runs in a process of its own, so that one that fails doesn't stop the rest.
set -euo pipefail
export LC_ALL=C
source=$(realpath "$1")/rattle
rattle=$(realpath "${2:-/usr/lib/rattle}")
cd "$(dirname "$0")"
out=build/tests
libs="-lpangocairo-1.0 -lpango-1.0 -lgobject-2.0 -lcairo -lxkbcommon"
standard=(core os access heap global alloc std)

mkdir -p $out
library=()
for crate in "${standard[@]}"; do
    library+=(--interface "$rattle/library/$crate.interface" --codegen-interface "$rattle/library/$crate.codegen-interface")
done

# step FOLDER STEP CRATE ARGUMENT..
step() {
    "$rattle/rattle" "$2" --library-crates core,os,access,heap,global,alloc,std \
        --crate-name "$3" --output "$1/$3.$2" "${@:4}"
}

# run CRATE ROOT DEPENDENCY..: its tests, in a folder of their own
run() {
    local name=$1 root=$2 folder=$out/$1 below=("${library[@]}") objects=("${standard[@]/#/$rattle/library/}") crate
    objects=("${objects[@]/%/.object}")
    mkdir -p "$folder"
    for crate in "${@:3}"; do
        below+=(--interface "build/$crate.interface" --codegen-interface "build/$crate.codegen-interface")
        objects+=("build/$crate.object")
    done
    step "$folder" test-list "$name" "${below[@]}" "$root"
    step "$folder" interface "$name" --tests "${below[@]}" "$root"
    step "$folder" codegen-interface "$name" --tests "${below[@]}" "$root"
    step "$folder" object "$name" --tests --baseline "${below[@]}" "$root" &
    local object=$!
    step "$folder" object harness --baseline "${below[@]}" --interface "$folder/$name.interface" \
        --codegen-interface "$folder/$name.codegen-interface" "$source/bazel/harness/plain.rt"
    wait $object
    objects+=("$folder/$name.object" "$folder/harness.object")
    step "$folder" imports harness "${objects[@]}"
    cp "$folder/harness.imports" "$folder/imports.o"
    cc -o "$folder/image" "$folder/imports.o" $libs
    step "$folder" link harness --unproved --image "$folder/image" "${objects[@]}"
    chmod +x "$folder/harness.link"
}

[ -e build/ai_calendar.object ] || ./build.sh "$rattle"
run dates dates/src/lib.rt
run ai_calendar ai-calendar/src/main.rt dates
for name in dates ai_calendar; do
    # No test here does IO in a clause, so the second program, for those that do, is empty.
    : > $out/$name/none
    bash "$source/bazel/run_tests.sh" $out/$name/harness.link $out/$name/none $out/$name/$name.test-list 4
done
