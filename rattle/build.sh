#!/bin/bash
# Build the calendar with the Rattle compiler that toolchain.sh made:
#   ./build.sh [RATTLE]               the default is /usr/lib/rattle
# and then, to install:
#   sudo ./install.sh                 into /
#   ./install.sh "$PKG"               into a package
#
# --unproved: this compiler has no prover. Numbers and indices are checked as the program runs, but
# Rattle makes no guarantees for such a build.
set -euo pipefail
export LC_ALL=C
rattle=$(realpath "${1:-/usr/lib/rattle}")
cd "$(dirname "$0")"
out=build
libs="-lpangocairo-1.0 -lpango-1.0 -lgobject-2.0 -lcairo -lxkbcommon"
standard=(core os access heap global alloc std)

mkdir -p $out
library=()
for crate in "${standard[@]}"; do
    library+=(--interface "$rattle/library/$crate.interface" --codegen-interface "$rattle/library/$crate.codegen-interface")
done

# step STEP CRATE ARGUMENT..
step() {
    "$rattle/rattle" "$1" --library-crates core,os,access,heap,global,alloc,std \
        --crate-name "$2" --output "$out/$2.$1" "${@:3}"
}

echo "dates"
step interface dates "${library[@]}" dates/src/lib.rt
step codegen-interface dates "${library[@]}" dates/src/lib.rt
step object dates --baseline "${library[@]}" dates/src/lib.rt &
dates=$!
echo "ai-calendar"
step object ai_calendar --baseline "${library[@]}" \
    --interface $out/dates.interface --codegen-interface $out/dates.codegen-interface ai-calendar/src/main.rt
wait $dates

# The C libraries are in a program of their own, the image, that the linker puts ours into.
objects=("${standard[@]/#/$rattle/library/}")
objects=("${objects[@]/%/.object}" $out/dates.object $out/ai_calendar.object)
step imports ai_calendar "${objects[@]}"
cp $out/ai_calendar.imports $out/imports.o
cc -o $out/image $out/imports.o $libs
step link ai_calendar --unproved --image $out/image "${objects[@]}"
install -m 755 $out/ai_calendar.link $out/ai-calendar
echo "$PWD/$out/ai-calendar"
