#!/bin/sh
# Mesa's Vulkan driver for virtio-gpu (venus: Vulkan handed to the host's
# GPU) built from Mesa 26's sources, in place of Debian trixie's (Mesa
# 25.0). Mesa 25.0's venus lacks VK_KHR_load_store_op_none, which DXVK
# (Direct3D 8 to 11 on Vulkan) requires since 2.7: DXVK then skipped the
# GPU and drew with the processor (llvmpipe). Only libvulkan_virtio.so is
# built (no OpenGL, no other driver): Debian's ICD file already names it.
#
# Usage: tools/linux/mesavenus.sh <tree> <cache directory>
# Needs a C compiler, ninja, python3-venv (meson and mako come from PyPI
# into the cache), and the headers of libdrm, Wayland, zlib and zstd.
# Without them Debian's driver stays, with a warning.
set -eu
ROOT=$1
CACHE=$(mkdir -p "$2" && cd "$2" && pwd)
VERSION=26.0.3
SUM=ddb7443d328e89aa45b4b6b80f077bf937f099daeca8ba48cabe32aab769e134
LIB=$ROOT/usr/lib/x86_64-linux-gnu/libvulkan_virtio.so
[ -f "$LIB" ] || exit 0

for tool in cc ninja pkg-config python3; do
    if ! command -v $tool >/dev/null; then
        echo "mesavenus: warning: no $tool, venus stays Debian's (DXVK draws with the processor)" >&2
        exit 0
    fi
done
if ! pkg-config --exists libdrm wayland-client wayland-scanner zlib libzstd; then
    echo "mesavenus: warning: no libdrm, Wayland, zlib or zstd headers, venus stays Debian's (DXVK draws with the processor)" >&2
    exit 0
fi

BUILT=$CACHE/libvulkan_virtio-$VERSION.so
if [ ! -f "$BUILT" ]; then
    if [ ! -x "$CACHE/venv/bin/meson" ]; then
        python3 -m venv "$CACHE/venv"
        "$CACHE/venv/bin/pip" install -q --disable-pip-version-check 'meson>=1.4' mako pyyaml packaging
    fi
    TAR=$CACHE/mesa-$VERSION.tar.xz
    if [ ! -f "$TAR" ]; then
        for url in "https://archive.mesa3d.org/mesa-$VERSION.tar.xz" \
                   "https://archive.ubuntu.com/ubuntu/pool/main/m/mesa/mesa_$VERSION.orig.tar.xz"; do
            curl -sSfL -o "$TAR.part" "$url" && echo "$SUM  $TAR.part" | sha256sum -c --status && break
            rm -f "$TAR.part"
        done
        [ -f "$TAR.part" ] || { echo "mesavenus: no mesa-$VERSION.tar.xz with the expected SHA-256" >&2; exit 1; }
        mv "$TAR.part" "$TAR"
    fi
    rm -rf "$CACHE/src" "$CACHE/build"
    mkdir -p "$CACHE/src"
    tar xJf "$TAR" -C "$CACHE/src" --strip-components=1
    PATH=$CACHE/venv/bin:$PATH meson setup "$CACHE/build" "$CACHE/src" -Dbuildtype=release \
        -Dvulkan-drivers=virtio -Dgallium-drivers= -Dplatforms=wayland -Dglx=disabled \
        -Degl=disabled -Dgbm=disabled -Dopengl=false -Dgles1=disabled -Dgles2=disabled \
        -Dllvm=disabled -Dvalgrind=disabled -Dlibunwind=disabled -Dzstd=enabled \
        -Dvulkan-layers= -Dtools= -Dbuild-tests=false -Dexpat=disabled >"$CACHE/build.log" 2>&1 \
        && PATH=$CACHE/venv/bin:$PATH ninja -C "$CACHE/build" src/virtio/vulkan/libvulkan_virtio.so >>"$CACHE/build.log" 2>&1 \
        || { echo "mesavenus: the build failed, see $CACHE/build.log:" >&2; tail -30 "$CACHE/build.log" >&2; exit 1; }
    strip --strip-unneeded -o "$BUILT" "$CACHE/build/src/virtio/vulkan/libvulkan_virtio.so"
    rm -rf "$CACHE/src" "$CACHE/build"
fi
cp "$BUILT" "$LIB"
echo "mesavenus: venus from Mesa $VERSION"
