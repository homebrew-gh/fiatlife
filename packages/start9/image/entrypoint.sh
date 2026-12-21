#!/bin/sh
# Run the FiatLife server CLI with the data folder on the package volume.
# `fiatlife-run serve` is the daemon; the StartOS actions use the same wrapper for
# bootstrap, reclaim, backup and restore (those need the server stopped: one process per folder).
set -eu
: "${FIATLIFE_DATA:=/data/server}"
mkdir -p "$FIATLIFE_DATA"
chmod 700 "$FIATLIFE_DATA"
export FIATLIFE_DATA
exec /usr/local/bin/fiatlife "$@"
