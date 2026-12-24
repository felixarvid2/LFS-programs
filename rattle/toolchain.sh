#!/bin/bash
# Build a Rattle compiler from https://github.com/anthropics/rattle:
#   ./toolchain.sh RATTLE FOLDER      e.g. ./toolchain.sh ~/rattle "$PKG/usr/lib/rattle"
#
# This is stage 0 and 1 of Rattle's own bootstrap.sh, and then its standard library. The compiler has
# no prover and no optimizer, so what it builds is unproved. The other stages add both, but need 32 GB
# of memory and several hours more.
#
# It takes hours. A run goes on from where the last one stopped, if RATTLE still has its build/ folder.
# Only the last step, from "survey" on, starts over.
# Needs the Rust toolchain that antt/rust-toolchain.toml names, with the target
# x86_64-unknown-linux-musl, and crates.io.
set -euo pipefail
source=$(realpath "$1")/rattle
mkdir -p "$2"
folder=$(realpath "$2")

cd "$source"
source bootstrap/steps.sh
mkdir -p build/stage1
export ANTT_CACHE_DIR=$PWD/build/stage1/antt-cache

if [ ! -x build/stage1/bootstrap ]; then
    echo "AnTT"
    build_antt
    generate_sources
    bootstrap/mounts/generate.sh
    echo "The compiler"
    compile_with_antt build/stage1/bootstrap
fi

echo "The standard library"
mkdir -p "$folder/library"
compile build/stage1/bootstrap "$folder/library" library/std
install -m 755 build/stage1/bootstrap "$folder/rattle"
install -m 644 LICENSE NOTICE "$folder"
