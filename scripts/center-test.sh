#!/bin/sh
set -eu
cargo build --locked
(cd frontend && npm run build)
cargo test --locked center_browser_and_cli -- --ignored --nocapture
