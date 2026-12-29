#!/usr/bin/env bash
# Prints the release channel (beta or stable) for a tag.
#
# Usage: scripts/release-channel.sh <tag> [annotated-tag-message]
#
# Beta rule (same as the "Decide whether this is a prerelease" step from the
# installer PR #20, and mirrored by manifest::release_channel_for_tag):
#   beta if the version has a prerelease id (contains '-'),
#   or the annotated tag message contains "beta" (case-insensitive).
#   Otherwise stable.
set -euo pipefail

tag="${1:?usage: release-channel.sh <tag> [annotated-tag-message]}"
message="${2:-}"
version="${tag#v}"

if [[ "${version}" == *-* ]]; then
  echo beta
elif grep -qi 'beta' <<< "${message}"; then
  echo beta
else
  echo stable
fi
