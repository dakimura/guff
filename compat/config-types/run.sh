#!/usr/bin/env bash
# Print the types of golangci-lint's config keys, see main.go. Redirect it to
# crates/guff-lint/src/golangci-config-types.txt. Needs the network the first time.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
version="${1:-v$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["golangci_lint"])' "$here/../pins.json")}"
work="$(mktemp -d)"
cp "$here/main.go" "$work/"
cd "$work"
module="$(go mod download -json "github.com/golangci/golangci-lint/v2@$version" |
  python3 -c 'import json,sys; print(json.load(sys.stdin)["Dir"])')"
# The dependencies at the versions golangci-lint itself is built with.
sed 's|^module .*|module config-types|' "$module/go.mod" >go.mod
cat "$module/go.sum" >go.sum
go mod edit -require "github.com/golangci/golangci-lint/v2@$version"
echo "# golangci-lint $version"
go run -mod=mod .
