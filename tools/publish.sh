#!/usr/bin/env bash
set -euo pipefail
out=target/publish
key=${1:?signing key file required}
git config user.name 'github-actions[bot]'
git config user.email '41898282+github-actions[bot]@users.noreply.github.com'
git config gpg.format ssh
git config user.signingkey "$key"
git add -u -- Cargo.toml Cargo.lock plugins crates/pio-parser/Cargo.toml tools/board-helper/Cargo.toml
git add plugins/*/CHANGELOG.md
git diff --cached --check
if ! git diff --cached --quiet; then
  git commit -S -m 'chore(release): update plugin versions and changelogs'
fi
refs=(HEAD:refs/heads/main)
jq -r '.tags[]' "$out/plan.json" > "$out/tags"
while read -r tag; do
  git tag -s "$tag" -m "$tag"
  refs+=("refs/tags/$tag")
done < "$out/tags"
gh auth setup-git
git push --atomic origin "${refs[@]}"
gh release list --limit 100 --json tagName,isDraft > "$out/releases.json"
jq -c '.builds[]' "$out/plan.json" > "$out/builds.jsonl"
while read -r build; do
  tag=$(jq -r .tag <<< "$build")
  title=$(jq -r .title <<< "$build")
  assets=("$out/packages/$(jq -r .asset <<< "$build")")
  if [[ $(jq -r .folder <<< "$build") == electronics ]]; then
    helper="$out/openidea-board-helper-linux-x86_64"
    cp target/release/openidea-board-helper "$helper"
    ssh-keygen -Y sign -f "$key" -n file "$helper"
    ssh-keygen -Y verify -f tools/release-signers -I "$(git config user.email)" -n file -s "$helper.sig" < "$helper"
    assets+=("$helper" "$helper.sig")
  fi
  if jq -e --arg tag "$tag" 'any(.[]; .tagName == $tag and .isDraft)' "$out/releases.json" >/dev/null; then
    gh release upload "$tag" "${assets[@]}" --clobber
    gh release edit "$tag" --draft=false --title "$title" --notes-file "$out/$tag.md"
  else
    gh release create "$tag" --verify-tag --title "$title" --notes-file "$out/$tag.md" "${assets[@]}"
  fi
done < "$out/builds.jsonl"
