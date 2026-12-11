"""Run an older client and a current client against the same current TLS server."""

import argparse
import fcntl
import json
import os
from pathlib import Path
import shutil
import subprocess

from attachment_legacy import digest, open_client, request, stop_client
from deployment import Deployment
from host import ROOT, Results, new_run


def execute(args):
    current = json.loads(args.current_receipt.read_text())
    old = json.loads(args.old_receipt.read_text())
    assert digest(args.current_server) == current['artifacts']['cords-server']
    assert digest(args.current_client) == current['artifacts']['cords-dev']
    assert digest(args.old_client) == old['artifacts']['cords-dev']
    run = new_run()
    print(f'RUN={run}', flush=True)
    results = Results(run)
    deployment = Deployment(run, args.current_source, args.current_server)
    owner = legacy = None
    try:
        deployment.start()
        owner = open_client(args.current_client, args.current_source, run / 'owner', deployment.ca)
        legacy = open_client(args.old_client, args.old_source, run / 'legacy', deployment.ca)
        request(owner, 'trust', origin=deployment.origin)
        request(owner, 'claim-ownership', code=deployment.claim_code())
        request(legacy, 'trust', origin=deployment.origin)
        device = request(legacy, 'request-admission')['device_id']
        request(owner, 'approve', device=device)
        request(legacy, 'authenticate')
        control = request(owner, 'create-with-mode', name='legacy text control', mode='public')
        shared = request(owner, 'create-with-mode', name='mixed attachment route', mode='public')
        request(legacy, 'send', route=shared, body='legacy text before attachment')
        object_id = request(owner, 'attachment-stage', route=shared,
                            synthetic_text='synthetic mixed-version attachment')
        message_id = request(owner, 'attachment-send', route=shared, object=object_id, body='current attachment')
        failure = request(legacy, 'sync', False)
        assert '426' in failure or 'UPGRADE_REQUIRED' in failure
        request(legacy, 'send', route=control, body='legacy control remains usable')
        history = request(legacy, 'history', route=control)
        assert history[-1]['body'] == 'legacy control remains usable'
        assert request(owner, 'attachment-verify', route=shared, message=message_id,
                       synthetic_text='synthetic mixed-version attachment')
        (run / 'binary-identities.json').write_text(json.dumps({
            'older_client': old, 'current_executables': current['artifacts'],
        }, indent=2))
        results.record('CORDS-FUNC-ATTACHMENT-012', 'pass', 'Legacy reader gets explicit upgrade at the attachment boundary and retains text-only route access')
    except (AssertionError, OSError, KeyError, RuntimeError, ValueError, subprocess.SubprocessError) as error:
        results.record('CORDS-FUNC-ATTACHMENT-012', 'fail', type(error).__name__)
    finally:
        stop_client(legacy)
        stop_client(owner)
        try:
            deployment.close()
        finally:
            for vault in ('owner', 'legacy'):
                if (run / vault).is_dir():
                    shutil.rmtree(run / vault)
            for path in ('tls/ca.key', 'tls/server.key', 'server.log', 'postgres.log'):
                (run / path).unlink(missing_ok=True)
    return 0 if all(case['state'] == 'pass' for case in results.cases) else 1


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for option in ('current-source', 'current-server', 'current-client', 'current-receipt',
                   'old-source', 'old-client', 'old-receipt'):
        parser.add_argument(f'--{option}', type=Path, required=True)
    args = parser.parse_args()
    os.umask(0o077)
    with (ROOT / 'suite.lock').open('a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        return execute(args)


if __name__ == '__main__':
    raise SystemExit(main())
