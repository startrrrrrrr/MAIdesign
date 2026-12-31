#!/bin/sh
set -eu
base=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
export MAIDESIGN_FURNITURE="${MAIDESIGN_FURNITURE:-$base/immersive_furniture/cache}"
if [ "${1:-}" = "library" ] || [ "${1:-}" = "pair" ]; then
  exec "$base/maidesign" "$@"
fi
if [ "$#" -eq 0 ]; then
  exec "$base/maidesign" dot --help
fi
exec "$base/maidesign" dot "$@" --svoxel "$base/svoxel"
