#!/usr/bin/env bash
set -euo pipefail
out=target/publish
key=${1:?publisher key file required}
mkdir -p "$out/packages"
jq -r '.builds[] | [.folder, .asset] | @tsv' "$out/plan.json" > "$out/packages.tsv"
while read -r folder asset; do
  unzip -q "target/$folder.oiplugin" -d "$out/$folder"
  openidea-plugin pack "$out/$folder" --publisher santoro-mariano --key "$key" --out "$out/packages/$asset"
done < "$out/packages.tsv"
openidea-plugin index "$out/packages" --publisher santoro-mariano --name 'Mariano Santoro' --key "$key"
grep -Fq 'pJyye7yo31SZCKN9XuY8KWSIYnERmLmK7L/plekwOZQ=' "$out/packages/index.json"
