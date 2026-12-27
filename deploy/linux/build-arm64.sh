#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
test -s web/dist/index.html || { echo 'Build web/dist first' >&2; exit 1; }
target=aarch64-unknown-linux-gnu
package=$(cargo pkgid --locked -p lumen-hub)
version=${package##*@}
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || exit 1
out="target/v$version/release"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/lumen/build}"
tc="$HOME/.cache/lumen/arm64-tools"
if command -v aarch64-linux-gnu-gcc >/dev/null; then
    export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc
elif [[ -x "$tc/usr/bin/aarch64-linux-gnu-gcc-13" ]]; then
    # Ubuntu cross packages unpacked into a private sysroot on the build host.
    export PATH="$tc/usr/bin:$PATH"
    export LD_LIBRARY_PATH="$tc/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
    export CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc-13
    export AR_aarch64_unknown_linux_gnu=aarch64-linux-gnu-ar
    export CFLAGS_aarch64_unknown_linux_gnu="--sysroot=$tc"
    export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc-13
    export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=--sysroot=$tc"
elif [[ $(uname -m) != aarch64 ]]; then
    echo 'Install gcc-aarch64-linux-gnu and libc6-dev-arm64-cross' >&2
    exit 1
fi
cargo build --locked --release --target "$target" -p lumen-hub
mkdir -p "$out"
cp "$CARGO_TARGET_DIR/$target/release/lumen-hub" "$out/lumen-hub"
(cd "$out" && sha256sum lumen-hub | tee lumen-hub.sha256)
