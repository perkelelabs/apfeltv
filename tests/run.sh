#!/bin/bash
# Full test gate, all in Podman. Usage: tests/run.sh PYATV_CHECKOUT
# The end-to-end test talks to pyatv's fake Apple TV, so the receiver side is independent code.
set -euo pipefail
cd "$(dirname "$0")/.."
pyatv=$(realpath "${1:?usage: tests/run.sh PYATV_CHECKOUT}")
name=apfeltv-fake-$$
trap 'podman rm -f -t 1 "$name" >/dev/null' EXIT
podman run -d --name "$name" --security-opt label=disable -v "$pyatv":/pyatv-src:ro \
    -v "$PWD/tests":/t:ro -v apfeltv-pip:/root/.cache/pip docker.io/library/python:3.13-slim sh -c '
    cp -r /pyatv-src /pyatv
    pip install -q --root-user-action=ignore /pyatv "srptools==1.0.1" pytest pytest-asyncio pytest-aiohttp deepdiff
    exec python -u /t/fake_atv.py' >/dev/null
for _ in $(seq 90); do
    podman logs "$name" 2>&1 | grep -q '^ready' && break
    sleep 1
done
podman run --rm --network "container:$name" --security-opt label=disable -v "$PWD":/src -w /src \
    -v apfeltv-cargo-home:/usr/local/cargo/registry -v apfeltv-cargo-target:/target \
    -e CARGO_TARGET_DIR=/target -e APFELTV_FAKE_ATV=127.0.0.1:49999 \
    docker.io/library/rust:1-alpine sh -ec '
    apk add -q musl-dev
    rustup component add rustfmt clippy >/dev/null 2>&1
    cargo fmt --check
    cargo clippy -q --all-targets -- -D warnings
    cargo test -q
    cargo build -q --release
    install -D /target/release/apfeltv /target/release/apfeltvd -t /src/target/' || {
    podman logs "$name" 2>&1 | tail -20
    exit 1
}
gjs -m tests/model.test.js
