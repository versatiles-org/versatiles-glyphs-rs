#!/usr/bin/env bash
# Checks that a change keeps the rendered glyphs byte-identical, e.g. the move to other
# font crates (#23). It renders every font in ../versatiles-fonts/fonts twice: with
# --sdf-step 1 (the default, where any change shows) and --sdf-step 4 (what
# versatiles-fonts publishes).
#
#   scripts/compare_glyphs.sh reference   # before the change: render the reference
#   scripts/compare_glyphs.sh             # after the change: render again and compare
#
# Both renderings go to target/glyph-compare/. Exits with 1 if any file differs.
set -euo pipefail
cd "$(dirname "$0")/.."

fonts=../versatiles-fonts/fonts
out=target/glyph-compare
steps=(1 4)

[ -d "$fonts" ] || { echo "missing $fonts: check out versatiles-fonts next to this repo" >&2; exit 2; }

case "${1:-}" in
	reference) target="$out/reference" ;;
	"") target="$out/current" ;;
	*) echo "usage: $0 [reference]" >&2; exit 2 ;;
esac

if [ "$target" = "$out/current" ] && [ ! -f "$out/reference/commit.txt" ]; then
	echo "no reference yet: run '$0 reference' before changing the code" >&2
	exit 2
fi

cargo build --quiet --release --bin versatiles_glyphs

mkdir -p "$target"

for step in "${steps[@]}"; do
	echo "rendering with --sdf-step $step into $target/step$step"
	# --force empties the directory first, so no file of an earlier run survives.
	./target/release/versatiles_glyphs recurse "$fonts" --sdf-step "$step" --force -o "$target/step$step" \
		2> "$target/step$step.log"
done
{
	git describe --always --dirty
	git -C "$fonts" describe --always --dirty
} > "$target/commit.txt"

[ "$target" = "$out/reference" ] && exit 0

echo "reference: $(tr '\n' ' ' < "$out/reference/commit.txt")"
echo "current:   $(tr '\n' ' ' < "$out/current/commit.txt")"
status=0
for step in "${steps[@]}"; do
	files=$(find "$out/reference/step$step" -type f ! -name .DS_Store | wc -l | tr -d ' ')
	# Finder may add .DS_Store files when someone looks at the glyphs.
	if differences=$(diff -rq --exclude .DS_Store "$out/reference/step$step" "$out/current/step$step"); then
		echo "--sdf-step $step: all $files files identical"
		continue
	fi
	status=1
	echo "--sdf-step $step: $(echo "$differences" | wc -l | tr -d ' ') of $files files differ or exist on one side only:"
	# One line per font directory, with its number of differences.
	echo "$differences" \
		| sed -E "s#.*$out/(reference|current)/step$step/?([^/:]*).*#\2#" \
		| sort | uniq -c
done
[ "$status" -eq 0 ] || echo "details: diff -rq --exclude .DS_Store $out/reference $out/current"
exit "$status"
