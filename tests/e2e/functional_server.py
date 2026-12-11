"""Run existing policy integration procedures against a fresh PostgreSQL service."""

import argparse
import fcntl
import os
from pathlib import Path
import re
import secrets
import subprocess

from host import ROOT, Results, command, new_run, output, wait


PROCEDURES = {
    'CORDS-FUNC-WIRE-001': 'discovery_channel_snapshots_and_welcomes_observe_current_policy',
    'CORDS-FUNC-WIRE-002': 'application_and_history_reauthorize_current_channel_policy_and_exclusions',
    'CORDS-FUNC-WIRE-003': 'role_api_uses_current_delegation_and_rejects_stale_credentials_and_escalation',
    'CORDS-FUNC-WIRE-004': 'live_tls_notifications_recheck_channel_policy',
    'CORDS-FUNC-WIRE-005': 'enforced_fresh_owner_public_and_moderated_device_admission_are_independent',
    'CORDS-FUNC-WIRE-006': 'policy_loss_completes_real_mls_removal_and_requires_fresh_enrollment',
    'CORDS-FUNC-WIRE-007': 'parser_limits_and_device_session_revocation',
    'CORDS-FUNC-WIRE-008': 'root_revocation_invalidates_sessions_and_rejects_rollback',
    'CORDS-FUNC-WIRE-009': 'known_route_http_denies_old_session_in_both_channel_modes',
    'CORDS-FUNC-WIRE-010': 'discretionary_removal_evidence_survives_requester_and_allows_committer_takeover',
    'CORDS-FUNC-ATTACHMENT-005': 'attachment_transfers_over_authenticated_tls',
    'CORDS-FUNC-ATTACHMENT-006': 'attachment_quota_and_live_send_revocation_over_tls',
    'CORDS-FUNC-ATTACHMENT-008': 'attachments_reject_foreign_server_bindings_over_tls',
    'CORDS-FUNC-ATTACHMENT-009': 'attachment_global_quota_serializes_accounts_over_tls',
    'CORDS-FUNC-ATTACHMENT-010': 'attachment_capable_client_preserves_text_without_server_feature',
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('source', type=Path)
    parser.add_argument('--procedure', choices=PROCEDURES)
    args = parser.parse_args()
    source = args.source.resolve()
    if not source.is_relative_to(ROOT / 'runs') or not (source / 'Cargo.lock').is_file():
        parser.error('Use an extracted, verified acceptance source snapshot')
    with (ROOT / 'suite.lock').open('a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        return audit(source, args.procedure)


def audit(source, selected):
    run = new_run()
    results = Results(run)
    print('RUN=' + str(run), flush=True)
    name = run.name + '-functional-postgres'
    image = 'postgres@sha256:9b18b78397054fce88a9552e9d5a3ad5bb7fd258c5b3cc1c5028e46373d6ea8f'
    password = secrets.token_hex(24)
    created = False
    try:
        command(['docker', 'run', '-d', '--name', name, '--label', f'chat.cords.instance={run.name}',
                 '--memory', '1g', '--cpus', '2', '--env-file', '/dev/stdin', '-e', 'POSTGRES_USER=cords',
                 '-e', 'POSTGRES_DB=cords', '-p', '127.0.0.1::5432', image],
                input=f'POSTGRES_PASSWORD={password}\n', stdout=subprocess.DEVNULL)
        created = True
        wait(lambda: subprocess.run(['docker', 'exec', name, 'pg_isready', '-h', '127.0.0.1', '-U', 'cords'],
                                    capture_output=True).returncode == 0, 60, 'Functional PostgreSQL readiness')
        binding = output('docker', 'port', name, '5432/tcp')
        if not re.fullmatch(r'127\.0\.0\.1:\d+', binding):
            raise RuntimeError('Expected a loopback PostgreSQL binding')
        env = os.environ | dict(CORDS_TEST_DATABASE_URL=f'postgres://cords:{password}@{binding}/cords?sslmode=disable',
                                CARGO_TARGET_DIR=str(ROOT / 'cache/linux-target'), CARGO_BUILD_JOBS='2')
        cargo = Path.home() / '.cargo/bin/cargo'
        with (run / 'compile.log').open('w', encoding='utf-8') as log:
            command([cargo, '+1.97.1', 'test', '--locked', '--release', '-p', 'cords-server-core', '--no-run'],
                    cwd=source, env=env, stdout=log, stderr=subprocess.STDOUT, timeout=1200)
        for procedure, test in PROCEDURES.items():
            if selected and selected != procedure:
                continue
            with (run / f'{procedure}.log').open('w', encoding='utf-8') as log:
                outcome = subprocess.run([cargo, '+1.97.1', 'test', '--locked', '--release', '-p', 'cords-server-core',
                                          test, '--', '--ignored', '--test-threads=1'], cwd=source, env=env,
                                         stdout=log, stderr=subprocess.STDOUT, timeout=180, check=False)
            transcript = (run / f'{procedure}.log').read_text(encoding='utf-8')
            if outcome.returncode == 0 and '1 passed; 0 failed' in transcript:
                state = 'pass'
            elif '0 passed; 1 failed' in transcript:
                state = 'fail'
            else:
                state = 'error'
            results.record(procedure, state, test)
    except (RuntimeError, OSError, subprocess.SubprocessError) as exc:
        results.record('functional-server-infrastructure', 'error', type(exc).__name__)
    finally:
        if created:
            command(['docker', 'rm', '-fv', name], stdout=subprocess.DEVNULL, timeout=60)
        results.save()
    return 2 if any(case['state'] == 'error' for case in results.cases) else int(any(case['state'] == 'fail' for case in results.cases))


if __name__ == '__main__':
    raise SystemExit(main())
