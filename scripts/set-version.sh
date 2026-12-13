#!/usr/bin/env bash
set -euo pipefail

version=${1:-}
if ! [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "usage: set-version.sh X.Y.Z" >&2
  exit 1
fi

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

node -e '
const fs = require("fs");
const version = process.argv[1];
const edit = (file, fn) => {
  const text = fs.readFileSync(file, "utf8");
  const json = JSON.parse(text);
  fn(json);
  fs.writeFileSync(file, JSON.stringify(json, null, 2) + (text.endsWith("\n") ? "\n" : ""));
};
edit("package.json", (pkg) => {
  pkg.version = version;
});
edit("package-lock.json", (lock) => {
  lock.version = version;
  lock.packages[""].version = version;
});
' "$version"

echo "version set to $version"
