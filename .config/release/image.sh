#!/usr/bin/env bash
# Builds the container image that a release publishes, for amd64, as one OCI
# layout tar: out/release/image.tar. Uploads nothing. `build-oci-archive` is a
# tool of the release build machine.
set -euo pipefail

cd "$(git -C "$(dirname "${BASH_SOURCE[0]}")" rev-parse --show-toplevel)"
out=out/release
rm -rf "$out"
mkdir -p "$out"
nix build -L .#ci.fmo_server_image --out-link "$out/docker-archive"
build-oci-archive "$out/image.tar" "amd64=$out/docker-archive"
