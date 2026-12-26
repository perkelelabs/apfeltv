#!/bin/bash
# Build ApfelTV and its mirroring backend in Podman and install both for the current user.
set -euo pipefail
cd "$(dirname "$0")"
doubletake_rev=3c768321b21e

# doubletake (Go) still does the mirroring. Pinned, with our fixes on top.
work=$(mktemp -d)
trap 'rm -rf "${work:?}"' EXIT
git clone -q https://github.com/omarroth/doubletake "$work/doubletake"
git -C "$work/doubletake" checkout -q "$doubletake_rev"
for patch in "$PWD"/patches/*.patch; do git -C "$work/doubletake" apply "$patch"; done
podman run --rm --security-opt label=disable -v "$work/doubletake":/src -w /src \
    -v doubletake-go:/root/go -v doubletake-gocache:/root/.cache/go-build \
    -v doubletake-dnf:/var/cache/libdnf5 registry.fedoraproject.org/fedora:45 sh -ec '
    dnf -y -q --setopt=install_weak_deps=False --setopt=keepcache=1 install golang gcc make git \
        pkgconf-pkg-config gstreamer1-devel gstreamer1-plugins-base-devel fdk-aac-free-devel
    git config --global --add safe.directory /src
    make'
podman run --rm --security-opt label=disable -v "$PWD":/src -w /src \
    -v apfeltv-cargo-home:/usr/local/cargo/registry -v apfeltv-cargo-target:/target \
    -e CARGO_TARGET_DIR=/target docker.io/library/rust:1-alpine sh -ec '
    apk add -q musl-dev
    cargo build -q --release --locked
    install -D /target/release/apfeltv /target/release/apfeltvd -t /src/target/'

install -Dm755 "$work/doubletake/bin/doubletake" target/apfeltv target/apfeltvd -t ~/.local/bin
install -Dm644 systemd/apfeltv.service -t ~/.config/systemd/user
systemctl --user daemon-reload
systemctl --user try-restart apfeltv.service
./install-extension.sh
