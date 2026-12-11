"""Run a current acceptance driver against a checksum-verified older server."""

import argparse
import fcntl
import hashlib
import json
import os
from pathlib import Path
import secrets
import select
import shutil
import subprocess

from deployment import Deployment
from host import ROOT, Results, new_run


def digest(path):
    with path.open('rb') as binary:
        return hashlib.file_digest(binary, 'sha256').hexdigest()


def read_reply(client):
    ready, _, _ = select.select([client.stdout], [], [], 30)
    if not ready:
        raise TimeoutError('compatibility client response timed out')
    return json.loads(client.stdout.readline())


def request(client, operation, expected=True, **fields):
    client.stdin.write(json.dumps(dict(id=operation, op=operation, **fields)) + '\n')
    client.stdin.flush()
    reply = read_reply(client)
    if reply.get('id') != operation or reply.get('ok') is not expected:
        raise AssertionError(f'{operation}: unexpected compatibility response')
    return reply.get('result') if expected else reply.get('error', '')


def open_client(binary, source, vault, ca):
    client = subprocess.Popen(
        [str(binary), '--state', str(vault), '--migrations',
         str(source / 'migrations/sqlite'), '--ca', str(ca), '--passphrase-stdin'],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
        text=True,
    )
    try:
        client.stdin.write(secrets.token_urlsafe(24) + '\n')
        client.stdin.flush()
        assert read_reply(client)['event'] == 'ready'
        return client
    except BaseException:
        stop_client(client)
        raise


def stop_client(client):
    if client is not None and client.poll() is None:
        client.terminate()
        client.wait(timeout=10)


def exercise(args):
    old_receipt = json.loads((args.old_source.parent / 'build-receipt.json').read_text())
    new_receipt = json.loads(args.client_receipt.read_text())
    assert digest(args.old_binary) == old_receipt['artifacts']['cords-server']
    assert digest(args.client_binary) == new_receipt['artifacts']['cords-dev']
    run = new_run()
    print(f'RUN={run}', flush=True)
    results = Results(run)
    deployment = Deployment(run, args.old_source, args.old_binary)
    client = None
    try:
        deployment.start()
        client = open_client(args.client_binary, args.current_source, run / 'vault', deployment.ca)
        request(client, 'trust', origin=deployment.origin)
        request(client, 'claim-ownership', code=deployment.claim_code())
        route = request(client, 'create-with-mode', name='legacy protocol text', mode='public')
        request(client, 'send', route=route, body='synthetic text before attachment negotiation')
        failure = request(client, 'attachment-stage', False, route=route,
                          synthetic_text='synthetic attachment compatibility fixture')
        assert 'CORDS_ATTACHMENT_FORMAT_REQUIRED' in failure
        assert request(client, 'attachment-staged') == []
        request(client, 'send', route=route, body='synthetic text after attachment negotiation')
        assert len(request(client, 'history', route=route)) == 2
        (run / 'binary-identities.json').write_text(json.dumps({
            'older_server_revision': old_receipt['source_revision'],
            'older_server_sha256': digest(args.old_binary),
            'current_client_sha256': digest(args.client_binary),
        }, indent=2))
        results.record('CORDS-FUNC-ATTACHMENT-011', 'pass', 'Current client and older server preserve text and reject attachment staging')
    except (AssertionError, OSError, KeyError, RuntimeError, ValueError, subprocess.SubprocessError) as error:
        results.record('CORDS-FUNC-ATTACHMENT-011', 'fail', type(error).__name__)
    finally:
        stop_client(client)
        try:
            deployment.close()
        finally:
            if (run / 'vault').is_dir():
                shutil.rmtree(run / 'vault')
            for name in ('tls/ca.key', 'tls/server.key', 'server.log', 'postgres.log'):
                (run / name).unlink(missing_ok=True)
    return 0 if all(case['state'] == 'pass' for case in results.cases) else 1


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for path in ('old-source', 'old-binary', 'current-source', 'client-binary', 'client-receipt'):
        parser.add_argument(f'--{path}', type=Path, required=True)
    args = parser.parse_args()
    os.umask(0o077)
    with (ROOT / 'suite.lock').open('a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        return exercise(args)


if __name__ == '__main__':
    raise SystemExit(main())
