#!/bin/sh
# Builds a QEMU that gives the guest Vulkan through virtio-gpu (venus), for
# the graphical tests of justOS's GPU path: QEMU 10.1 with virglrenderer
# 1.3 (built with venus), and tools/qemu/egl-surfaceless.patch, which lets
# -display egl-headless run without a render node (a CI runner has no GPU:
# OpenGL then comes from Mesa's llvmpipe and Vulkan from lavapipe) and
# screendump take the picture egl-headless reads back from a GL scanout.
#
# Usage: scripts/build-qemu-venus.sh [directory]
# The default directory is build/qemu-venus; the binary ends up in
# <directory>/bin/qemu-system-x86_64 and virglrenderer in <directory>/lib
# (run QEMU with LD_LIBRARY_PATH=<directory>/lib). Needs a C compiler,
# ninja, meson, python3-venv, glib, pixman, libslirp, libepoxy, libgbm,
# libdrm, libvulkan and the EGL headers.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
DIR=$(mkdir -p "${1:-$HERE/../build/qemu-venus}" && cd "${1:-$HERE/../build/qemu-venus}" && pwd)
QEMU=10.1.0
VIRGL=1.3.0
SRC=$DIR/src
mkdir -p "$SRC"
cd "$SRC"

if [ ! -f "$DIR/lib/pkgconfig/virglrenderer.pc" ]; then
    [ -d virglrenderer-$VIRGL ] ||
        curl -fsSL "https://gitlab.freedesktop.org/virgl/virglrenderer/-/archive/$VIRGL/virglrenderer-$VIRGL.tar.gz" | tar xz
    meson setup virglrenderer-$VIRGL/build virglrenderer-$VIRGL --prefix="$DIR" --libdir=lib \
        --buildtype=release -Dvenus=true -Dtests=false
    ninja -C virglrenderer-$VIRGL/build install
fi

if [ ! -x "$DIR/bin/qemu-system-x86_64" ]; then
    if [ ! -d qemu-$QEMU ]; then
        curl -fsSL "https://download.qemu.org/qemu-$QEMU.tar.xz" | tar xJ
        patch -d qemu-$QEMU -p1 < "$HERE/../tools/qemu/egl-surfaceless.patch"
    fi
    mkdir -p qemu-$QEMU/build
    cd qemu-$QEMU/build
    [ -f build.ninja ] || PKG_CONFIG_PATH="$DIR/lib/pkgconfig" ../configure --prefix="$DIR" \
        --target-list=x86_64-softmmu --enable-kvm --enable-slirp --enable-opengl \
        --enable-virglrenderer --disable-docs --disable-tools --disable-werror
    ninja qemu-system-x86_64
    mkdir -p "$DIR/bin"
    cp qemu-system-x86_64 "$DIR/bin/"
fi
echo "built $DIR/bin/qemu-system-x86_64"
