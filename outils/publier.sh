#!/bin/bash
# Publie une version du jeu : le lanceur des joueurs la prend à sa prochaine ouverture.
#
#   outils/publier.sh 0.12 SpaceBattle-0.12-windows.zip
#
# L'archive doit contenir SpaceBattle/space-battle.exe. Tout va sur la branche
# « versions » : version.txt, que lit le lanceur, et les deux dernières archives
# (GitHub peut donner l'ancien version.txt pendant quelques minutes). La branche
# n'a jamais qu'un commit, pour que le dépôt ne grossisse pas à chaque version.
set -euo pipefail
version=$1 archive=$(realpath "$2")
branch=versions
address=${ADDRESS:-https://github.com/sirlimo/space-battle/raw/$branch}
remote=$(git remote get-url "${REMOTE:-origin}")

[[ $version =~ ^[0-9][0-9.]*$ ]] || { echo "Version invalide : $version" >&2; exit 1; }
list=$(unzip -l "$archive")
grep -q ' SpaceBattle/space-battle\.exe$' <<< "$list" || { echo "Le jeu n'est pas dans l'archive" >&2; exit 1; }

name=$(git config user.name) email=$(git config user.email)
folder=$(mktemp -d)
trap 'rm -rf "$folder"' EXIT
cd "$folder"
git init -q
git config user.name "$name"
git config user.email "$email"
git remote add origin "$remote"
before=
if [ -n "$(git ls-remote origin "refs/heads/$branch")" ]; then
    git fetch -q --depth 1 origin "$branch"
    before=$(git rev-parse FETCH_HEAD)
    git checkout -q FETCH_HEAD -- .
fi

file=SpaceBattle-$version-windows.zip
kept=$(sed -n 's|^url=.*/||p' version.txt 2>/dev/null || true)
find . -maxdepth 1 -name 'SpaceBattle-*-windows.zip' ! -name "$kept" -delete
cp "$archive" "$file"
printf 'version=%s\nurl=%s\nsize=%s\nsha256=%s\n' "$version" "$address/$file" \
    "$(stat -c %s "$file")" "$(sha256sum "$file" | cut -d' ' -f1)" > version.txt

git checkout -q --orphan publication
git add -A
git commit -q -m "Version $version"
# Refusé si quelqu'un d'autre a publié entre-temps.
git push -q --force-with-lease="$branch:$before" origin "HEAD:refs/heads/$branch"
echo "Version $version publiée."
