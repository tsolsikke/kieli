#!/bin/sh
# kieli-wayland を、musl で静的にビルドする(docs/stage2-design.md の 9 の決定 2 の条件)。
#
# 使い方:
#     tools/build-musl.sh
#
# 要るもの: musl-gcc(musl-tools)、meson、ninja、bison、curl、sha256sum、tar、xz
# できるもの: target/x86_64-unknown-linux-musl/release/kieli-wayland
#
# libxkbcommon は、Seinas の tools/build-musl-libs.sh と同じ版(1.6.0)を、SHA-256 を確かめてソースから作り、
# 静的ライブラリ(target/musl-libs/lib/libxkbcommon.a)をリンクする。keymap は、コンポジタから届いた文字列から
# 作るので、実行の時に xkb のファイルは読まない。
set -eu

XKBCOMMON_VERSION=1.6.0
XKBCOMMON_URL="https://xkbcommon.org/download/libxkbcommon-${XKBCOMMON_VERSION}.tar.xz"
XKBCOMMON_SHA256=0edc14eccdd391514458bc5f5a4b99863ed2d651e4dd761a90abf4f46ef99c2b

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
prefix="$root/target/musl-libs"
work="$prefix/build"
mkdir -p "$work"

if [ ! -f "$prefix/lib/libxkbcommon.a" ]; then
    file="$work/$(basename "$XKBCOMMON_URL")"
    if [ ! -f "$file" ]; then
        curl --fail --location --silent --show-error --retry 3 --retry-all-errors --retry-delay 2 \
            --output "$file.part" "$XKBCOMMON_URL"
        mv "$file.part" "$file"
    fi
    echo "$XKBCOMMON_SHA256  $file" | sha256sum --check --quiet
    rm -rf "$work/libxkbcommon-$XKBCOMMON_VERSION"
    tar -xf "$file" -C "$work"
    cat > "$work/musl-cross.ini" <<CROSS
[binaries]
c = 'musl-gcc'
ar = 'ar'
strip = 'strip'

[host_machine]
system = 'linux'
cpu_family = 'x86_64'
cpu = 'x86_64'
endian = 'little'

[built-in options]
c_args = ['-ffile-prefix-map=$work=/build', '-ffile-prefix-map=$root=/kieli']
CROSS
    src="$work/libxkbcommon-$XKBCOMMON_VERSION"
    meson setup "$src/build-musl" "$src" \
        --cross-file "$work/musl-cross.ini" \
        --prefix "$prefix" \
        --libdir lib \
        --buildtype release \
        --default-library static \
        -Db_staticpic=true \
        -Denable-tools=false \
        -Denable-x11=false \
        -Denable-docs=false \
        -Denable-wayland=false \
        -Denable-xkbregistry=false \
        -Denable-bash-completion=false \
        -Dxkb-config-root=/usr/share/X11/xkb \
        -Dxkb-config-extra-path=/etc/xkb \
        -Dx-locale-root=/usr/share/X11/locale
    ninja -C "$src/build-musl" install
    mkdir -p "$prefix/licenses"
    cp "$src/LICENSE" "$prefix/licenses/libxkbcommon-$XKBCOMMON_VERSION.LICENSE"
fi

# ほかで設定された RUSTFLAGS が混ざらないようにする。
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS CARGO_BUILD_RUSTFLAGS
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="-L native=$prefix/lib"
cargo build --release --locked --target x86_64-unknown-linux-musl -p kieli-wayland

out=target/x86_64-unknown-linux-musl/release/kieli-wayland
echo "できたもの:"
ls -l "$out"
file "$out"
