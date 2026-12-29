#!/usr/bin/env bash
# Mirror a GitHub release and all of its assets (including .sig files and
# update-manifest.json) from the private source repo to the public
# the-homemade/oxide-releases repo using the authenticated `gh` CLI.
#
# Usage:
#   scripts/mirror-release.sh <tag>
# Example:
#   scripts/mirror-release.sh v0.1.6

set -euo pipefail

if [ "$#" -ne 1 ] || [ -z "$1" ]; then
  echo "Usage: $0 <tag>" >&2
  exit 1
fi

TAG="$1"
SRC_REPO="${OXIDE_SOURCE_REPO:-the-homemade/oxide}"
DST_REPO="${OXIDE_RELEASES_REPO:-the-homemade/oxide-releases}"

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "${TMP_DIR}"' EXIT

echo "Fetching release metadata for ${TAG} from ${SRC_REPO}..."
META_JSON="$(gh release view "${TAG}" --repo "${SRC_REPO}" --json name,body,isPrerelease)"
TITLE="$(python3 -c 'import json,sys; d=json.loads(sys.argv[1]); print(d.get("name") or sys.argv[2])' "${META_JSON}" "${TAG}")"
IS_PRE="$(python3 -c 'import json,sys; d=json.loads(sys.argv[1]); print("true" if d.get("isPrerelease") else "false")' "${META_JSON}")"
python3 -c 'import json,sys; d=json.loads(sys.argv[1]); print(d.get("body") or "")' "${META_JSON}" > "${TMP_DIR}/notes.md"

echo "Downloading all release assets for ${TAG}..."
mkdir -p "${TMP_DIR}/assets"
gh release download "${TAG}" --repo "${SRC_REPO}" --dir "${TMP_DIR}/assets"

shopt -s nullglob
FILES=("${TMP_DIR}/assets"/*)
if [ "${#FILES[@]}" -eq 0 ]; then
  echo "Error: release ${TAG} in ${SRC_REPO} has no assets to mirror." >&2
  exit 1
fi

PRERELEASE_FLAG=()
if [ "${IS_PRE}" = "true" ] || [[ "${TAG}" == *-* ]]; then
  PRERELEASE_FLAG=(--prerelease)
fi

if gh release view "${TAG}" --repo "${DST_REPO}" >/dev/null 2>&1; then
  echo "Release ${TAG} already exists in ${DST_REPO}; updating assets and notes..."
  gh release edit "${TAG}" --repo "${DST_REPO}" --title "${TITLE}" --notes-file "${TMP_DIR}/notes.md"
  gh release upload "${TAG}" "${FILES[@]}" --repo "${DST_REPO}" --clobber
else
  echo "Creating release ${TAG} in ${DST_REPO}..."
  gh release create "${TAG}" "${FILES[@]}"     --repo "${DST_REPO}"     --title "${TITLE}"     --notes-file "${TMP_DIR}/notes.md"     "${PRERELEASE_FLAG[@]}"
fi

echo "Mirrored ${TAG} (${#FILES[@]} assets) to https://github.com/${DST_REPO}/releases/tag/${TAG}"
