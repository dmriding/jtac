#!/bin/sh
# BLUF: remakes tests/fixtures/presence.json beside it, the hardware-key waivers M24's
# reader table judges (DESIGN.md section 15.3). Builds OpenSSH's test authenticator
# (regress/misc/sk-dummy) from the release tarball and signs through it; CI never runs this.
# Needs a C compiler and OpenSSL and zlib headers; the build matches the local ssh-keygen.
# Usage, from the repository root: sh crates/jtac/tests/fixtures/presence.sh openssh-10.2p1.tar.gz
set -eu
tarball=${1:?usage: presence.sh <openssh-10.2p1.tar.gz>}
want=ccc42c0419937959263fa1dbd16dafc18c56b984c03562d2937ce56a60f798b2
got=$(sha256sum "$tarball" | cut -d' ' -f1)
[ "$got" = "$want" ] || { echo "sha256 $got is not openssh-10.2p1's $want" >&2; exit 1; }
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
tar -xzf "$tarball" -C "$work"
src="$work/openssh-10.2p1"
(cd "$src" && ./configure -q >/dev/null && make -s libssh.a openbsd-compat/libopenbsd-compat.a \
    regress/misc/sk-dummy/sk-dummy.so >/dev/null)
cargo build -q -p jtac
JTAC_SK_DUMMY="$src/regress/misc/sk-dummy/sk-dummy.so" JTAC_BIN="$PWD/target/debug/jtac" \
    cargo run -q -p jtac --example presence_fixtures
echo "wrote crates/jtac/tests/fixtures/presence.json"
