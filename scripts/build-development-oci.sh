#!/usr/bin/env bash
# Build and sign a Cords image in an explicitly designated development registry.
set -euo pipefail
umask 077

if (( $# != 5 )); then
  echo "Usage: $0 SOURCE_REVISION amd64|arm64 DEVELOPMENT_REPOSITORY BUILDER OUTPUT_DIRECTORY" >&2
  exit 2
fi
revision=$1
architecture=$2
repository=$3
builder=$4
output=$5
[[ $revision =~ ^[a-f0-9]{40}$ && $architecture =~ ^(amd64|arm64)$ ]]
[[ $repository =~ ^[a-z0-9.-]+(:[0-9]+)?/[a-z0-9._/-]+$ ]]
case "$repository" in
  ghcr.io/*|pubcode.archuser.org/*|docker.io/*)
    echo "Select a dedicated development registry" >&2; exit 2 ;;
esac
: "${CORDS_DEV_COSIGN_KEY:?Provide a development signing key}"
: "${CORDS_DEV_COSIGN_PUB:?Provide its development public key}"
: "${COSIGN_PASSWORD?Supply the development signing password}"

source_directory=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p -- "$output"
output=$(cd "$output" && pwd)
reference="$repository:dev-${revision:0:12}-$architecture"
metadata="$output/build-$architecture.json"
docker buildx build --builder "$builder" --platform "linux/$architecture" \
  --file "$source_directory/deploy/Dockerfile" --build-arg "VCS_REF=$revision" \
  --build-arg "VERSION=dev-${revision:0:12}" --provenance=mode=min \
  --metadata-file "$metadata" --tag "$reference" --push "$source_directory"
digest=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["containerimage.digest"])' "$metadata")
[[ $digest =~ ^sha256:[a-f0-9]{64}$ ]]

# This private registry and development key do not use the public release
# transparency log. Both signing and verification are by immutable digest.
cosign sign --yes --new-bundle-format=false --use-signing-config=false \
  --tlog-upload=false --key "$CORDS_DEV_COSIGN_KEY" "$repository@$digest"
cosign verify --insecure-ignore-tlog --key "$CORDS_DEV_COSIGN_PUB" \
  "$repository@$digest" > "$output/verified-$architecture.json"
printf 'revision=%s\narchitecture=linux/%s\nimage=%s@%s\n' \
  "$revision" "$architecture" "$repository" "$digest" | tee "$output/receipt-$architecture.txt"
