#!/usr/bin/env bash
# Faza 45: what lisek-server's build.rs puts into the binary, checked on a
# tiny crate that uses the same build.rs (seconds, not a server build):
#  1. the commit and branch of a git checkout get into the binary;
#  2. a new commit gets in on an incremental build (no `cargo clean`);
#  3. an uncommitted change sets the "modified locally" flag;
#  4. LISEK_GIT_COMMIT / LISEK_GIT_BRANCH / LISEK_REPO win over git;
#  5. without .git (an archive) and without variables: unknown, empty.
# Usage: bash tools/phase45_build_info_check.sh   (prints BUILD_INFO_OK)
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
crate="$work/app/LisekMovie-Backend/lisek-server"
mkdir -p "$crate/src"
cp "$here/LisekMovie-Backend/lisek-server/build.rs" "$crate/build.rs"
cat >"$crate/Cargo.toml" <<'TOML'
[package]
name = "build-info-probe"
version = "1.0.0-beta"
edition = "2024"
[workspace]
TOML
cat >"$crate/src/main.rs" <<'RS'
fn main() {
    println!("commit={} branch={} dirty={} repo={} dist={} date_set={}",
        env!("LISEK_BUILD_COMMIT"), env!("LISEK_GIT_BRANCH"), env!("LISEK_GIT_DIRTY"),
        env!("LISEK_REPO"), env!("LISEK_DISTRIBUTION"), !env!("LISEK_GIT_COMMIT_DATE").is_empty());
}
RS
export CARGO_TARGET_DIR="$work/target"
unset LISEK_GIT_COMMIT LISEK_BUILD_COMMIT LISEK_GIT_BRANCH LISEK_GIT_DIRTY LISEK_REPO LISEK_DISTRIBUTION LISEK_GIT_COMMIT_DATE
run() { (cd "$crate" && cargo run -q 2>/dev/null); }
fail() { echo "FAIL: $*"; exit 1; }
cd "$work/app"
git init -q -b main
git config user.email t@example.com
git config user.name test
git remote add origin https://github.com/someone/LisekFork.git
echo "x" >README
git add -A
git commit -q -m first
first=$(git rev-parse HEAD)
out=$(run)
echo "1: $out"
[[ "$out" == *"commit=$first branch=main dirty= repo=someone/LisekFork"* && "$out" == *"date_set=true"* ]] || fail "commit of the checkout"

echo "y" >>README
git commit -q -am second
second=$(git rev-parse HEAD)
out=$(run)
echo "2: $out"
[[ "$out" == *"commit=$second"* ]] || fail "the new commit after an incremental build"

echo "// edit" >>"$crate/src/main.rs"
out=$(run)
echo "3: $out"
[[ "$out" == *"dirty=1"* ]] || fail "modified locally"
git checkout -q -- "$crate/src/main.rs"

out=$(cd "$crate" && LISEK_GIT_COMMIT=e4dc5f172ff4da2470a9f6bcfa7fe916773ae2c4 LISEK_GIT_BRANCH=main LISEK_REPO=LisekMovieApp/LisekMovie-app LISEK_DISTRIBUTION=docker cargo run -q 2>/dev/null)
echo "4: $out"
[[ "$out" == *"commit=e4dc5f172ff4da2470a9f6bcfa7fe916773ae2c4 branch=main dirty= repo=LisekMovieApp/LisekMovie-app dist=docker"* ]] || fail "variables first"

rm -rf "$work/app/.git"
out=$(run)
echo "5: $out"
[[ "$out" == *"commit= branch= dirty= repo=LisekMovieApp/LisekMovie-app dist= date_set=false"* ]] || fail "no .git: unknown"
echo BUILD_INFO_OK
