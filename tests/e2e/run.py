#!/usr/bin/env python3
"""Windows/Linux orchestration entry point; application tests execute on .54."""
import argparse
import json
from pathlib import Path
import shlex
import subprocess
import sys
import time

from snapshot import snapshot

HOST = '192.168.86.54'
REMOTE = '/mnt/1tb-disk/cords-e2e'

# IDs stay stable when display names or requirement references change.
PROCEDURES = {
    'CORDS-INFRA-001': ('infrastructure', None),
    'CORDS-IDENTITY-001': ('scenario', 'identity'),
    'CORDS-MESSAGE-001': ('scenario', 'messaging'),
    'CORDS-PUBLIC-001': ('scenario', 'public'),
    'CORDS-POLICY-001': ('scenario', 'permissions'),
    'CORDS-PROFILE-001': ('scenario', 'profiles'),
    'CORDS-RECOVERY-001': ('scenario', 'resilience'),
    'CORDS-SECURITY-001': ('scenario', 'security'),
    'CORDS-API-001': ('scenario', 'wire-security'),
    'CORDS-FUNC-RBAC-001': ('scenario', 'role-matrix'),
}

# A group selects available procedures. It does not declare the group accepted.
GROUPS = {
    'category:api': 'wire-security',
    'category:headless': 'identity,messaging,public,permissions,profiles',
    'category:security': 'security',
    'category:deployment': 'resilience',
    'category:e2e': 'messaging,public,permissions,profiles,resilience',
    'checkpoint:1': 'identity,security',
    'checkpoint:2': 'resilience',
    'checkpoint:3': 'identity',
    'checkpoint:4': 'identity,wire-security',
    'checkpoint:5': 'permissions',
    'checkpoint:6': 'public,messaging',
    'checkpoint:7': 'messaging,security',
    'checkpoint:8': 'messaging',
    'checkpoint:9': 'messaging,resilience',
    'milestone:v0.1': 'identity',
    'milestone:v0.2': 'identity,permissions,wire-security',
    'milestone:v0.3': 'messaging,resilience,security',
}


def checked(argv, **kwargs):
    return subprocess.run(argv, check=True, **kwargs)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('mode', choices=('smoke', 'full', 'scenario', 'resilience', 'gui', 'infrastructure', 'procedure', 'group'))
    p.add_argument('scenario', nargs='?')
    p.add_argument('--expectations', type=Path, help='Temporary assertion overrides for harness failure validation')
    p.add_argument('--skip-build', action='store_true')
    p.add_argument('--fixture', choices=('normal', 'missing-result', 'provisioning-failure'), default='normal')
    a = p.parse_args()
    selection = {'mode': a.mode, 'selector': a.scenario}
    if a.mode == 'procedure':
        if a.scenario not in PROCEDURES:
            p.error('procedure ID must be one of: ' + ', '.join(PROCEDURES))
        a.mode, a.scenario = PROCEDURES[a.scenario]
    elif a.mode == 'group':
        if a.scenario == 'category:infrastructure':
            a.mode, a.scenario = PROCEDURES['CORDS-INFRA-001']
        elif a.scenario in GROUPS:
            a.mode, a.scenario = 'selection', GROUPS[a.scenario]
        else:
            p.error('group must be one of: category:infrastructure, ' + ', '.join(GROUPS))
    root = Path(__file__).resolve().parents[2]
    local = root / 'target/e2e' / time.strftime('%Y%m%d-%H%M%S')
    local.mkdir(parents=True)
    (local / 'selection.json').write_text(json.dumps(selection, indent=2) + '\n', encoding='utf-8')
    archive = local / 'source.tar.gz'
    manifest = snapshot(root, archive)
    # Bootstrap only the framework script through /tmp; all subsequent payloads live on the dedicated disk.
    checked(['scp', str(Path(__file__).with_name('framework.py')), HOST + ':/tmp/cords-e2e-framework.py'])
    checked(['ssh', '-o', 'BatchMode=yes', HOST, 'python3 /tmp/cords-e2e-framework.py'])
    payload = [str(path) for path in Path(__file__).parent.iterdir() if path.suffix in ('.py', '.sh')]
    checked(['scp', *payload, HOST + ':' + REMOTE + '/tools/'])
    identity = manifest['archive_sha256']
    remote_archive = REMOTE + '/sources/' + identity + '.tar.gz'
    remote_manifest = REMOTE + '/sources/' + identity + '.json'
    checked(['scp', str(archive), HOST + ':' + remote_archive])
    checked(['scp', str(archive.with_suffix('.json')), HOST + ':' + remote_manifest])
    if a.mode == 'infrastructure':
        args = ['python3', REMOTE + '/tools/host.py', 'infrastructure', '--fixture', a.fixture]
    else:
        args = ['python3', REMOTE + '/tools/suite.py', a.mode]
        if a.scenario:
            args += [a.scenario]
        args += ['--archive', remote_archive, '--manifest', remote_manifest]
        if a.skip_build:
            args += ['--skip-build']
        if a.expectations:
            remote_expectations = REMOTE + '/sources/' + identity + '-expectations.json'
            checked(['scp', str(a.expectations), HOST + ':' + remote_expectations])
            args += ['--expectations', remote_expectations]
    run = None
    with (local / 'orchestrator.log').open('w', encoding='utf-8') as log:
        process = subprocess.Popen(['ssh', '-o', 'BatchMode=yes', HOST, shlex.join(args)],
                                   stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding='utf-8')
        for line in process.stdout:
            print(line, end='', flush=True)
            log.write(line)
            log.flush()
            if line.startswith('RUN='):
                run = line.strip()[4:]
            if line.startswith('GUI='):
                context_path = line.strip()[4:]
                if not run or context_path != run + '/gui/context.json':
                    raise RuntimeError('GUI context outside owned run')
                checked(['scp', HOST + ':' + context_path, str(local / 'gui-context.json')])
                checked(['scp', HOST + ':' + run + '/tls/ca.crt', str(local / 'gui-ca.crt')])
                print('Windows GUI context:', local / 'gui-context.json', flush=True)
        status = process.wait()
    if run:
        if not run.startswith(REMOTE + '/runs/cords-e2e-') or any(c in run for c in (' ', '..', '\n')):
            raise RuntimeError('invalid remote artifact path')
        (local / 'remote-run.txt').write_text(run + '\n')
        checked(['scp', HOST + ':' + run + '/results.json', HOST + ':' + run + '/junit.xml',
                 HOST + ':' + run + '/events.jsonl', str(local)])
    print('Local evidence:', local)
    return status


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, subprocess.CalledProcessError, RuntimeError) as exc:
        print('Infrastructure error:', exc, file=sys.stderr)
        sys.exit(2)
