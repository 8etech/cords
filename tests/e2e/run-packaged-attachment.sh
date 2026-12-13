#!/usr/bin/env bash
# Run the private X11 attachment procedure with same-revision release packages.
set -euo pipefail
umask 077
suite=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
candidate=$(realpath "${1:?Provide the verified source and package run directory}")
revision=${2:?Provide the built source revision}
suite_revision=${3:?Provide the executable test suite revision}
shift 3
[[ "$candidate" == /mnt/1tb-disk/cords-e2e/runs/* ]]
[[ "$revision" =~ ^[0-9a-f]{40}$ && "$suite_revision" =~ ^[0-9a-f]{40}$ ]]
client="$candidate/client/cords-client-linux-x86_64-0.1.0.tar.gz"
server="$candidate/server/cords-server-linux-x86_64-0.1.0.tar.gz"
binary="$candidate/server-runtime/cords-server"
(cd "$candidate" && sha256sum -c source.tar.gz.sha256)
(cd "$candidate/client" && sha256sum -c "$(basename "$client").sha256")
(cd "$candidate/server" && sha256sum -c "$(basename "$server").sha256")
install -d -m 700 "$candidate/server-runtime"
tar -xf "$server" -C "$candidate/server-runtime" --strip-components=1
python3 - "$client" "$server" "$binary" "$revision" "$suite_revision" <<'RECEIPTS'
import hashlib
import json
from pathlib import Path
import sys

client, server, binary = map(Path, sys.argv[1:4])
revision, suite_revision = sys.argv[4:]

for receipt, files in (
    (client.parent / 'build-receipt.json', [client]),
    (server.parent.parent / 'build-receipt.json', [server, binary]),
):
    artifacts = {}
    for file in files:
        with file.open('rb') as stream:
            artifacts[file.name] = hashlib.file_digest(stream, 'sha256').hexdigest()
    receipt.write_text(json.dumps(dict(source_revision=revision, test_suite_revision=suite_revision,
                                       artifacts=artifacts), indent=2) + '\n')
RECEIPTS
transcript=$(mktemp)
trap 'rm -f -- "$transcript"' EXIT
set +e
python3 "$suite/isolated_desktop.py" "$client" "$candidate/source" --server-binary "$binary" --attachment-smoke "$@" |
    tee "$transcript"
status=${PIPESTATUS[0]}
set -e
run=$(sed -n 's,^RUN=\(/mnt/1tb-disk/cords-e2e/runs/cords-e2e-[a-z0-9-]*\)$,\1,p' "$transcript")
if [[ -n "$run" && -d "$run" ]]; then
    evidence="/opt/agent/artifacts/cords/${run##*/}"
    install -d -m 700 "$evidence"
    for file in results.json events.jsonl junit.xml native-environment.txt deployment.json native-host-faults.jsonl; do
        [[ ! -f "$run/$file" ]] || install -m 600 "$run/$file" "$evidence/$file"
    done
    for file in "$run"/cords-e2e-*-desktop.json; do
        [[ ! -f "$file" ]] || install -m 600 "$file" "$evidence/guest.json"
    done
    if [[ -d "$run/native-attachment" ]]; then
        install -d -m 700 "$evidence/native-attachment"
        for file in "$run"/native-attachment/*; do
            case "${file##*/}" in
                *.png|native-results.jsonl|verified-downloads.jsonl|synthetic-save-trace.txt|native-faults.txt|native-publication-boundaries.jsonl)
                    install -m 600 "$file" "$evidence/native-attachment/${file##*/}" ;;
            esac
        done
    fi
    install -m 600 "$candidate/source.tar.gz.sha256" "$evidence/source.tar.gz.sha256"
    install -m 600 "$candidate/client/build-receipt.json" "$evidence/client-build-receipt.json"
    install -m 600 "$candidate/build-receipt.json" "$evidence/server-build-receipt.json"
fi
exit "$status"
