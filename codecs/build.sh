#!/usr/bin/env bash
# Makes FastRec-Codecs.dll, on Linux, from the published sources of its three
# parts:
#   bash codecs/build.sh dist
# Needs: gcc-mingw-w64-x86-64 g++-mingw-w64-x86-64 nasm cmake ninja-build meson
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
to=$(mkdir -p "$1" && cd "$1" && pwd)
work=${CODECS_WORK:-$(mktemp -d)}
mkdir -p "$work"
cd "$work"
cross=x86_64-w64-mingw32
low="-include $here/low_priority.h -I$here"

# folder, SHA-256, address
fetch() {
    [ -d "$1" ] && return
    curl -fsSL --retry 5 --retry-delay 3 -o "$1.tar" "$3"
    echo "$2  $1.tar" | sha256sum -c --quiet
    mkdir "$1.new"
    tar xf "$1.tar" -C "$1.new" --strip-components=1
    mv "$1.new" "$1"
}
fetch svt 95ce8fc2381ba707e65ac8b9b2e165915bfbe9cd4d2f7b0f58d64ce31bd98f6d \
    https://gitlab.com/AOMediaCodec/SVT-AV1/-/archive/v4.3.0/SVT-AV1-v4.3.0.tar.gz
fetch x264 41606cb8e788a7f8c4514290646d4ba5c7bc68d9e1ccd1a73f446a90546913eb \
    http://archive.ubuntu.com/ubuntu/pool/universe/x/x264/x264_0.164.3108%2Bgit31e19f9.orig.tar.gz
fetch dav1d 401813f1f89fa8fd4295805aa5284d9aed9bc7fc1fdbe554af4292f64cbabe21 \
    http://archive.ubuntu.com/ubuntu/pool/universe/d/dav1d/dav1d_1.5.1.orig.tar.xz

if [ ! -f svt.done ]; then
    cat > svt.cmake <<E2
set(CMAKE_SYSTEM_NAME Windows)
set(CMAKE_SYSTEM_PROCESSOR AMD64)
set(CMAKE_C_COMPILER $cross-gcc)
set(CMAKE_CXX_COMPILER $cross-g++)
E2
    # Without AVX-512, which few PCs for games have and which is large.
    cmake -S svt -B svt-build -G Ninja -DCMAKE_TOOLCHAIN_FILE="$work/svt.cmake" -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_C_FLAGS="$low" -DBUILD_SHARED_LIBS=OFF -DBUILD_APPS=OFF -DBUILD_TESTING=OFF -DENABLE_AVX512=OFF -DLOG_QUIET=ON
    cmake --build svt-build
    touch svt.done
fi
if [ ! -f x264.done ]; then
    (cd x264 && ./configure --host=$cross --cross-prefix=$cross- --enable-static --disable-cli --bit-depth=8 \
        --chroma-format=420 --disable-opencl --disable-interlaced --extra-cflags="$low" && make -j"$(nproc)")
    touch x264.done
fi
if [ ! -f dav1d.done ]; then
    cat > dav1d.ini <<E2
[binaries]
c = '$cross-gcc'
ar = '$cross-ar'
strip = '$cross-strip'
windres = '$cross-windres'
[host_machine]
system = 'windows'
cpu_family = 'x86_64'
cpu = 'x86_64'
endian = 'little'
E2
    meson setup dav1d-build dav1d --cross-file dav1d.ini --buildtype=release --default-library=static \
        -Denable_tools=false -Denable_tests=false -Dbitdepths=8,16
    ninja -C dav1d-build
    touch dav1d.done
fi

$cross-gcc -O2 -Wall -Wextra -Werror -std=gnu11 -I"$here" -isystem svt/Source/API -isystem x264 -isystem dav1d/include \
    -isystem dav1d-build/include -shared -static -s -Wl,--no-insert-timestamp \
    -o "$to/FastRec-Codecs.dll" "$here/encode.c" "$here/decode.c" \
    "$(find svt-build svt/Bin -name 'libSvtAv1Enc.a' | head -1)" x264/libx264.a "$(find dav1d-build -name 'libdav1d.a')"

# Their licences go with it.
{
    echo "FastRec-Codecs.dll is made of three programs. Their sources, unchanged:"
    grep -oE '(https|http)://[^ ]*(SVT-AV1|x264|dav1d)[^ ]*' "$here/build.sh" | sort -u
    echo "How it is made: https://github.com/infinite667/FastRec/tree/main/codecs"
    for part in svt/LICENSE.md svt/PATENTS.md dav1d/COPYING x264/COPYING; do
        printf '\n\n========== %s ==========\n\n' "$part"
        cat "$part"
    done
} > "$to/FastRec-Codecs.txt"
sha256sum "$to/FastRec-Codecs.dll"
