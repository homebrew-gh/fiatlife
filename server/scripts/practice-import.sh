#!/usr/bin/env bash
# Practise importing an "Export everything" zip on this computer: a dry run, a real run and a second
# run, into a new throwaway folder. See docs/IMPORT_CHECKLIST.md.
#
# It prints counts, record addresses (like fiatlife/bill/…) and field names, never what a record
# says. Nothing is sent anywhere, and the zip is only read.
set -euo pipefail
umask 077

echo "FiatLife practice import"
if [ $# -ne 1 ]; then
  echo "Give it one thing: the path to your export zip, in quotes if it has spaces." >&2
  echo "  server/scripts/practice-import.sh \"PATH-TO-YOUR-ZIP\"" >&2
  exit 1
fi
zip=$1
zip=$(realpath -- "$zip")
for tool in jq unzip cargo; do
  command -v "$tool" >/dev/null || { echo "This needs $tool installed." >&2; exit 1; }
done
[ -f "$zip" ] || { echo "No such file: $zip" >&2; exit 1; }
cd "$(dirname "$0")/.."

echo "Step 1 of 4: building the server (a few minutes the first time)"
cargo build --locked
bin=$PWD/target/debug/fiatlife

out=$(mktemp -d "$HOME/fiatlife-practice.XXXXXX")
trap 'echo; echo "Everything this made is in $out"; echo "Delete it when you are done:"; echo "  rm -r $out"' EXIT
mkdir "$out/data"
unzip -p "$zip" manifest.json >"$out/manifest.json"
key=$(jq -er .pubkey "$out/manifest.json")

fiatlife() { "$bin" "$@" --data "$out/data" --timezone America/New_York; }
import() { # <report name> [flags]
  local name=$1
  shift
  fiatlife import --household home --user practice --zip "$zip" "$@" >"$out/$name.json" 2>"$out/$name.log" && return
  echo "The import stopped:" >&2
  tail -n 3 "$out/$name.log" >&2
  jq -r '.needs_look.problems[]? | "  \(.d_tag)  \(.field // "")"' "$out/$name.json" >&2 || true
  exit 1
}
ok=1
verdict() { # <passed?> <what>
  if [ "$1" = true ]; then echo "  OK    $2"; else echo "  LOOK  $2"; ok=0; fi
}

fiatlife bootstrap --username practice --npub "$key" --household home --title Practice >/dev/null 2>"$out/bootstrap.log"
echo "Step 2 of 4: dry run"
import dry-run --dry-run
echo "Step 3 of 4: real run, into the practice folder"
import real-run
echo "Step 4 of 4: the same again, which should add nothing"
import second-run

echo
echo "The export: made $(jq -r .exported_at "$out/manifest.json")"
jq -r 'if .complete then "  complete" else "  not complete:", (.problems[] | "    " + .) end' "$out/manifest.json"

echo
echo "Compare these with the current app:"
jq -r '.expected_in_app | to_entries[] | "  \(.key)\t\(.value)"' "$out/real-run.json" | tr _ ' ' | column -t -s "$(printf '\t')"

echo
echo "What happened to each type of record:"
jq -r '.types | to_entries[] | "  \(.key): \(.value.in_export.records) in the export; " + ([.value.outcomes | to_entries[] | "\(.value) \(.key)"] | join(", "))' "$out/real-run.json" | tr _ ' '

echo
echo "SimpleFIN address: $(jq -r .simplefin "$out/real-run.json" | tr _ ' ')"
jq -r '.files | "Files: \(.referenced) named by records, \(.stored) stored, \(.missing) missing"' "$out/real-run.json"

echo
echo "Needs a look:"
jq -r '[.needs_look | to_entries[] | select(.value != []) | "  \(.key):", (.value[] | "    \(.d_tag)  \(.field // "")")] | if . == [] then "  nothing" else .[] end' "$out/real-run.json"

echo
echo "Checks:"
same='del(.run_id, .dry_run, .started_utc, .finished_utc)'
verdict "$(jq -n --slurpfile a "$out/dry-run.json" --slurpfile b "$out/real-run.json" "(\$a[0] | $same) == (\$b[0] | $same)")" "the real run did what the dry run said"
verdict "$(jq '[.types[] | .in_export.records == ([.outcomes[]] | add)] | all' "$out/real-run.json")" "every record in the export is accounted for"
verdict "$(jq '.rows == .expected_in_app' "$out/real-run.json")" "every row the app should show was made"
verdict "$(jq '.needs_look.refused == []' "$out/real-run.json")" "no record was refused"
verdict "$(jq '([.rows[]] | add) == 0 and ([.types[].outcomes | has("written")] | any | not)' "$out/second-run.json")" "importing again added nothing"
if fiatlife check >"$out/check.log" 2>&1; then verdict true "the database is sound"; else verdict false "the database check (see check.log)"; fi

echo
if [ $ok = 1 ]; then echo "All checks passed. The counts are yours to compare."; else echo "Something needs a look before the real import."; fi
