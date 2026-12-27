#!/usr/bin/env bash
# Push cmd/guff/<release tag> at HEAD, unless the remote already has it.
#
#   scripts/ci/tag-go-wrapper.sh v0.12.1
#
# Asks the remote instead of fetching tags: actions/checkout writes the tag that
# triggered the run as a lightweight one, so when the real one is annotated,
# `git fetch --tags` refuses to replace it ("would clobber existing tag") and, with
# --quiet, exits 1 without a word. That failed the v0.12.1 release run after its
# assets were out.
set -euo pipefail

tag="cmd/guff/${1:?usage: tag-go-wrapper.sh <release tag>}"
ref="refs/tags/$tag"

# 0 = there, 2 = not there; anything else is a failed query, not an absent tag.
rc=0
git ls-remote --exit-code origin "$ref" || rc=$?
case "$rc" in
  0) echo "$tag already exists" ;;
  2) git push origin "HEAD:$ref" ;;
  *) echo "error: asking origin for $tag failed (exit $rc)" >&2; exit "$rc" ;;
esac
