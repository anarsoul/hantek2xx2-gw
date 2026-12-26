#!/bin/sh
# Builds the programs that gateware/test.sh needs, from the sources of fixed
# versions: yosys, prjtrellis with its database, and nextpnr with
# gateware/nextpnr-efb.patch and gateware/nextpnr-oddr.patch, and the part of its
# database for this FPGA.
# With other versions the same design and seed give another bitstream, whose
# clocks and delays are to be looked at again.
#
# Usage: gateware/tools.sh FOLDER
#
# The programs go to FOLDER/bin; the sources and the logs are in
# FOLDER/gateware-src, which is taken away at the end. JOBS is how many
# compilers run at a time, the number of processors if it is not set. It takes
# two hours of a processor, most of them for yosys. What is there already in the
# version that is asked for is not built again.
#
# After it: PATH=FOLDER/bin:$PATH gateware/test.sh FOLDER/share/trellis/database
#
# Needs git, curl, cmake, a C++ compiler, make, bison, flex, gawk, Python with
# its headers, Boost and Eigen: the packages for Ubuntu are in
# .github/workflows/build.yml.
set -eu

[ $# -eq 1 ] || { echo "Usage: gateware/tools.sh FOLDER" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$1/gateware-src" "$1/share/gateware-tools"
prefix=$(cd "$1" && pwd)
src=$prefix/gateware-src
jobs=${JOBS:-$(nproc)}

yosys=0.66
yosys_sha256=ba567ea7fbb1287e996aef8f20fe902f6fd408593aa50cfaea8ae0c9015ab872
prjtrellis=8e1feb3a8f8740962c409f85dc2e90bc2b178306
nextpnr=3e606a971db9d47a1119f483910160dc09d7f8c3

# The errors of a log, which others that run at the same time write to as well,
# and its end.
failed() {
    grep -n -i -A 6 -E '(^|[^a-z_.-])error[: ]|\*\*\* |undefined reference|not found' "$src/$1.log" | head -n 80
    echo "--- the end of $src/$1.log:"
    tail -n 15 "$src/$1.log"
    exit 1
}

# Whether the program is there in this version, and that it is from now on.
there() { [ "$(cat "$prefix/share/gateware-tools/$1" 2> /dev/null)" = "$2" ]; }
done_with() { echo "$2" > "$prefix/share/gateware-tools/$1"; }

# A commit of a repository alone, with its submodules.
fetch() {
    rm -rf "$2"
    git init --quiet "$2"
    git -C "$2" fetch --quiet --depth 1 "https://github.com/YosysHQ/$1" "$3"
    git -C "$2" checkout --quiet FETCH_HEAD
    git -C "$2" submodule --quiet update --init --recursive --depth 1
}

if ! there yosys "$yosys"; then
    echo "yosys $yosys"
    curl -sSfL -o "$src/yosys.tar.gz" \
        "https://github.com/YosysHQ/yosys/releases/download/v$yosys/yosys-src.tar.gz"
    echo "$yosys_sha256  $src/yosys.tar.gz" | sha256sum --check --quiet
    rm -rf "$src/yosys"
    mkdir "$src/yosys"
    tar -xzf "$src/yosys.tar.gz" -C "$src/yosys"
    # Nothing that it can do without for a script of commands.
    set -- PREFIX="$prefix" CONFIG=gcc ENABLE_TCL=0 ENABLE_READLINE=0 ENABLE_EDITLINE=0 \
        ENABLE_PLUGINS=0 ENABLE_ZLIB=0 ENABLE_PYOSYS=0
    make -C "$src/yosys" -j "$jobs" "$@" > "$src/yosys.log" 2>&1 \
        || failed yosys
    make -C "$src/yosys" "$@" install >> "$src/yosys.log" 2>&1 \
        || failed yosys
    done_with yosys "$yosys"
fi

if ! there prjtrellis "$prjtrellis"; then
    echo "prjtrellis $prjtrellis"
    fetch prjtrellis "$src/prjtrellis" "$prjtrellis"
    { cmake -S "$src/prjtrellis/libtrellis" -B "$src/trellis" -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_INSTALL_PREFIX="$prefix" -DCMAKE_INSTALL_LIBDIR=lib \
        && cmake --build "$src/trellis" -j "$jobs" \
        && cmake --install "$src/trellis"; } > "$src/trellis.log" 2>&1 \
        || failed trellis
    done_with prjtrellis "$prjtrellis"
fi

# Its database is made of that of prjtrellis.
patched="$nextpnr $prjtrellis $(cat "$here/nextpnr-efb.patch" "$here/nextpnr-oddr.patch" | sha256sum)"
if ! there nextpnr "$patched"; then
    echo "nextpnr $nextpnr with nextpnr-efb.patch and nextpnr-oddr.patch"
    fetch nextpnr "$src/nextpnr" "$nextpnr"
    git -C "$src/nextpnr" apply "$here/nextpnr-efb.patch" "$here/nextpnr-oddr.patch"
    { cmake -S "$src/nextpnr" -B "$src/build" -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_INSTALL_PREFIX="$prefix" -DARCH=himbaechel -DHIMBAECHEL_UARCH=machxo2 \
        -DHIMBAECHEL_MACHXO2_DEVICES=LCMXO2-1200 -DTRELLIS_INSTALL_PREFIX="$prefix" \
        -DBUILD_PYTHON=OFF -DBUILD_GUI=OFF -DBUILD_TESTS=OFF \
        && cmake --build "$src/build" -j "$jobs" \
        && cmake --install "$src/build"; } > "$src/nextpnr.log" 2>&1 \
        || failed nextpnr
    done_with nextpnr "$patched"
fi

rm -rf "$src"
