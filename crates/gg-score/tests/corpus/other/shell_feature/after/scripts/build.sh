#!/bin/sh
set -eu

cargo build --release
# web bundle
(cd web && npm ci && npm run build)
cp -r web/dist target/release/web
echo done
