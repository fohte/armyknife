#!/usr/bin/env bash

set -euo pipefail

RELEASE_SHA=${1:?release commit SHA is required}
MANIFEST_CONTENT=$(gh api \
  "repos/$GITHUB_REPOSITORY/contents/.release-please-manifest.json?ref=$RELEASE_SHA" \
  --jq .content)
RELEASE_VERSION=$(printf '%s' "$MANIFEST_CONTENT" | base64 --decode | jq -r '."."')
if [[ ! "$RELEASE_VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.-]+)?$ ]]; then
  echo "::error::Invalid release version '$RELEASE_VERSION' in manifest at $RELEASE_SHA" >&2
  exit 1
fi

RELEASE_TAG="v$RELEASE_VERSION"
TAG_REFS=$(gh api "repos/$GITHUB_REPOSITORY/git/matching-refs/tags/$RELEASE_TAG")
EXISTING_TAG_OBJECT=$(printf '%s' "$TAG_REFS" | jq -c \
  --arg ref "refs/tags/$RELEASE_TAG" \
  '[.[] | select(.ref == $ref) | .object] | first // empty')
if [[ -n "$EXISTING_TAG_OBJECT" ]]; then
  EXISTING_TAG_TYPE=$(printf '%s' "$EXISTING_TAG_OBJECT" | jq -r '.type')
  EXISTING_TAG_SHA=$(printf '%s' "$EXISTING_TAG_OBJECT" | jq -r '.sha')
  # Annotated tags point to tag objects, so resolve them before comparing commits.
  while [[ "$EXISTING_TAG_TYPE" == "tag" ]]; do
    EXISTING_TAG_OBJECT=$(gh api "repos/$GITHUB_REPOSITORY/git/tags/$EXISTING_TAG_SHA")
    EXISTING_TAG_TYPE=$(printf '%s' "$EXISTING_TAG_OBJECT" | jq -r '.object.type')
    EXISTING_TAG_SHA=$(printf '%s' "$EXISTING_TAG_OBJECT" | jq -r '.object.sha')
  done

  if [[ "$EXISTING_TAG_TYPE" != "commit" || "$EXISTING_TAG_SHA" != "$RELEASE_SHA" ]]; then
    echo "::error::Tag $RELEASE_TAG resolves to $EXISTING_TAG_TYPE $EXISTING_TAG_SHA instead of release commit $RELEASE_SHA" >&2
    exit 1
  fi
  echo "Tag $RELEASE_TAG already points to release commit $RELEASE_SHA" >&2
else
  gh api -X POST "repos/$GITHUB_REPOSITORY/git/refs" \
    -f "ref=refs/tags/$RELEASE_TAG" \
    -f "sha=$RELEASE_SHA" > /dev/null
  echo "Created tag $RELEASE_TAG on release commit $RELEASE_SHA" >&2
fi

printf '%s\n' "$RELEASE_TAG"
