#!/usr/bin/env bash
# Picks the version for a release of the checked-out commit, and prints it.
#
#   - prints nothing when this commit is already released (it has a tag v*);
#   - keeps the version in Cargo.toml when it has no tag yet: that is how a pull request
#     chooses a new minor or major version, and how a failed release is picked up again;
#   - otherwise writes the next free patch version to Cargo.toml and Cargo.lock.
#
# Needs the tags (`git fetch --tags`). Commits nothing; release.yml does that.
set -euo pipefail

released() { git rev-parse -q --verify "refs/tags/v$1" > /dev/null; }

if [ -n "$(git tag --points-at HEAD --list 'v*')" ]; then
  exit 0
fi

old=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
if ! printf '%s' "$old" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$'; then
  echo "Cargo.toml version '$old' is not like 1.2.3 or 1.2.3-rc.1" >&2
  exit 1
fi

new=$old
while released "$new"; do
  case "$new" in
    *-*) new=${new%%-*} ;; # 1.2.3-rc.1 is out: 1.2.3 comes next
    *) new="${new%.*}.$((${new##*.} + 1))" ;;
  esac
done

if [ "$new" != "$old" ]; then
  # The first `version` line of Cargo.toml, and this package's entry in Cargo.lock.
  awk -v new="$new" '!done && /^version = "/ { $0 = "version = \"" new "\""; done = 1 } 1' \
    Cargo.toml > Cargo.toml.new
  awk -v new="$new" '
    ours && /^version = "/ { $0 = "version = \"" new "\"" }
    { ours = ($0 == "name = \"speed-test-rs\"") } 1' Cargo.lock > Cargo.lock.new
  mv Cargo.toml.new Cargo.toml
  mv Cargo.lock.new Cargo.lock
fi
echo "$new"
