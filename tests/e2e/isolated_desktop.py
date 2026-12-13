"""Launch a verified Linux client package in an owned VM with a private X display."""

import argparse
import fcntl
import hashlib
import json
import os
from pathlib import Path
import shlex
import subprocess

from deployment import Deployment
from framework import prepare
from host import ROOT, Results, VM, command, new_run, wait


def digest(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('package', type=Path)
    parser.add_argument('server_source', type=Path)
    parser.add_argument('--server-binary', type=Path, help='Run-owned release binary listed in the server build receipt')
    parser.add_argument('--reuse-server-revision', help='Exact revision from the verified unchanged server package receipt')
    parser.add_argument('--three-accounts', action='store_true', help='Launch a third packaged client with its own vault')
    parser.add_argument('--attachment-smoke', action='store_true',
                        help='Exercise packaged attachment dialogs on public and MLS channels')
    parser.add_argument('--diagnose-seconds', type=int, default=0, choices=range(0, 241), metavar='0..240',
                        help='Leave a failed attachment run available for bounded native diagnosis')
    parser.add_argument('--attachment-delay', action='store_true',
                        help='Delay fixture attachment requests and exercise background navigation')
    selection = parser.add_mutually_exclusive_group()
    selection.add_argument('--save-edges', action='store_true',
                           help='Exercise synthetic local filesystem boundaries after GUI admission')
    selection.add_argument('--transfer-lifecycle', action='store_true',
                           help='Exercise active transfer staging, vault lock and application close')
    selection.add_argument('--crash-transfers', action='store_true',
                           help='Exercise abrupt native exits and vault switching during active transfers')
    selection.add_argument('--native-recovery', action='store_true',
                           help='Exercise interrupted native outgoing sends and packaged server restart')
    selection.add_argument('--transfer-revocation', action='store_true',
                           help='Revoke Send and Read through native channel overrides during transfers')
    selection.add_argument('--publication-crashes', action='store_true',
                           help='Interrupt the packaged Save operation at Linux syscall boundaries')
    args = parser.parse_args()
    if (args.transfer_lifecycle or args.crash_transfers or args.native_recovery or args.transfer_revocation) and not (
            args.attachment_smoke and args.attachment_delay):
        parser.error('Native transfer lifecycle procedures need the attachment smoke and delay options')
    if args.publication_crashes and not args.attachment_smoke:
        parser.error('--publication-crashes needs the attachment smoke option')
    package, source = args.package.resolve(), args.server_source.resolve()
    if not all(path.is_relative_to(ROOT / 'runs') for path in (package, source)):
        parser.error('Package and verified server source must be under the owned runs root')
    if not package.name.startswith('cords-client-linux-x86_64-') or package.suffixes[-2:] != ['.tar', '.gz']:
        parser.error('Expected a Linux client package')
    receipt = json.loads((package.parent / 'build-receipt.json').read_text())
    if digest(package) != receipt['artifacts'][package.name]:
        parser.error('Client package does not match its build receipt')
    server_receipt = json.loads((source.parent / 'build-receipt.json').read_text())
    if args.reuse_server_revision and args.reuse_server_revision != server_receipt['source_revision']:
        parser.error('Reused server revision does not match its build receipt')
    if args.attachment_smoke and not args.reuse_server_revision and receipt['source_revision'] != server_receipt['source_revision']:
        parser.error('Attachment acceptance requires packages from the same source revision')
    binary = args.server_binary.resolve() if args.server_binary else ROOT / 'cache/linux-target/release/cords-server'
    if args.server_binary and not binary.is_relative_to(source.parent):
        parser.error('Explicit server binary must stay in the verified server source run')
    if digest(binary) != server_receipt['artifacts']['cords-server']:
        parser.error('Cached server binary does not match the verified source run')
    with (ROOT / 'suite.lock').open('a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        return exercise(package, source, binary, args.three_accounts or args.attachment_smoke,
                        args.attachment_smoke, args.diagnose_seconds, args.attachment_delay, args.save_edges,
                        args.transfer_lifecycle, args.crash_transfers, args.native_recovery, args.transfer_revocation,
                        args.publication_crashes)


def exercise(package, source, binary, three_accounts=False, attachment_smoke=False,
             diagnose_seconds=0, attachment_delay=False, save_edges=False, transfer_lifecycle=False,
             crash_transfers=False, native_recovery=False, transfer_revocation=False, publication_crashes=False):
    prepare()
    run = new_run()
    results = Results(run)
    print('RUN=' + str(run), flush=True)
    server = Deployment(run, source, binary)
    vm = None
    desktop = None
    try:
        if attachment_delay:
            os.environ['CORDS_E2E_ATTACHMENT_DELAY_MS'] = '2400'
        if native_recovery:
            os.environ['CORDS_E2E_EVENT_FAULT'] = '1'
        if transfer_revocation:
            os.environ['CORDS_E2E_ATTACHMENT_AUDIT'] = '1'
        server.start()
        vm = VM(run, 'desktop')
        vm.start()
        vm.ssh('sudo apt-get update && sudo DEBIAN_FRONTEND=noninteractive apt-get install -y --no-upgrade '
               '--no-install-recommends xvfb xauth openbox x11-utils xdotool imagemagick x11vnc '
               'libx11-xcb1 libxcb-cursor0 libxcb-icccm4 libxcb-image0 libxcb-keysyms1 '
               'libxcb-render-util0 libxcb-shape0 libxcb-xinerama0 libxkbcommon-x11-0 '
               'libegl1 libgl1 libopengl0 libwayland-client0 libwayland-egl1 libvulkan1'
               + (' tesseract-ocr tesseract-ocr-eng strace xclip' if attachment_smoke else '')
               + (' gdb' if publication_crashes else ''), timeout=600)
        scp = ['scp', *vm.ssh_argv('')[1:-2]]
        for item, name in ((package, 'client.tar.gz'), (server.ca, 'cords-ca.crt'),
                           (Path(__file__).with_name('isolated-desktop.sh'), 'isolated-desktop.sh'),
                           (Path(__file__).with_name('isolated-desktop-input.sh'), 'isolated-desktop-input.sh')):
            command([*scp, item, f'testuser@{vm.ip}:{name}'], timeout=180)
        package_hash = digest(package)
        vm.ssh(f'test "$(sha256sum ~/client.tar.gz | cut -d" " -f1)" = {shlex.quote(package_hash)} '
               '&& mkdir ~/cords-package && tar -xf ~/client.tar.gz --strip-components=1 -C ~/cords-package')
        with (run / 'desktop.log').open('w', encoding='utf-8') as log:
            desktop = subprocess.Popen(vm.ssh_argv('bash ~/isolated-desktop.sh ~/cords-package ~/cords-desktop ~/cords-ca.crt'
                                                   f' {int(three_accounts)} {int(crash_transfers or native_recovery or publication_crashes)}'),
                                       stdout=log, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
        wait(lambda: subprocess.run(vm.ssh_argv('test -s ~/cords-desktop/control.env'),
                                    capture_output=True, check=False).returncode == 0, 60, 'Private X display readiness')
        (run / 'desktop-ready.json').write_text(json.dumps(dict(origin=server.origin, guest=vm.ip, package_sha256=package_hash)))
        results.record('CORDS-REMEDIATION-DESKTOP-SETUP', 'pass',
                       f'{3 if three_accounts else 2} packaged clients launched on private guest X11')
        if attachment_smoke:
            with (run / 'native-environment.txt').open('w', encoding='utf-8') as environment:
                vm.ssh('uname -srm; cat /etc/os-release; sha256sum ~/cords-package/bin/Cords; '
                       'dpkg-query -W xvfb openbox xdotool tesseract-ocr imagemagick',
                       stdout=environment, timeout=15)
            script = Path(__file__).with_name('native_attachment_smoke.py')
            command([*scp, script, f'testuser@{vm.ip}:{script.name}'], timeout=30)
            configuration = dict(origin=server.origin, claim=server.claim_code(), attachment_delay=attachment_delay,
                                 save_edges=save_edges, transfer_lifecycle=transfer_lifecycle,
                                 crash_transfers=crash_transfers, native_recovery=native_recovery,
                                 transfer_revocation=transfer_revocation, publication_crashes=publication_crashes)
            if publication_crashes:
                names = ('native_publication_crashes.py', 'native_publication_breakpoint.py')
                command([*scp, *(script.with_name(name) for name in names), f'testuser@{vm.ip}:'], timeout=30)
            try:
                if native_recovery or transfer_revocation:
                    from native_recovery_host import run_native_recovery
                    scripts = ['native_attachment_recovery.py']
                    if transfer_revocation:
                        scripts.append('native_attachment_revocation.py')
                    command([*scp, *(script.with_name(name) for name in scripts), f'testuser@{vm.ip}:'], timeout=30)
                    run_native_recovery(vm, server, f'python3 ~/{script.name}', configuration)
                else:
                    command(vm.ssh_argv(f'python3 ~/{script.name}'), input=json.dumps(configuration),
                            timeout=650, stdout=subprocess.DEVNULL)
            except subprocess.TimeoutExpired:
                results.record('CORDS-NATIVE-ATTACHMENT-DRIVER', 'error',
                               'Native procedure interrupted. See recorded results.')
            except subprocess.CalledProcessError as error:
                if error.returncode != 1:
                    results.record('CORDS-NATIVE-ATTACHMENT-DRIVER', 'error',
                                   f'Native procedure exit {error.returncode}')
                elif diagnose_seconds:
                    print(f'Native diagnosis window is open for up to {diagnose_seconds}s.', flush=True)
                    # Keep credentials and windows on the private guest. The
                    # operator signals completion by creating diagnosis-done.
                    try:
                        wait(lambda: subprocess.run(vm.ssh_argv('test -e ~/cords-desktop/diagnosis-done'),
                                                    capture_output=True, check=False).returncode == 0,
                             diagnose_seconds, 'native diagnosis')
                    except RuntimeError:
                        pass
            finally:
                evidence = run / 'native-attachment'
                evidence.mkdir(mode=0o700)
                command([*scp, '-r', f'testuser@{vm.ip}:native-attachment/.', evidence], timeout=60)
                result_path = evidence / 'native-results.jsonl'
                if result_path.exists():
                    for line in result_path.read_text().splitlines():
                        item = json.loads(line)
                        results.record(item['procedure'], item['state'], item['detail'])
                else:
                    results.record('CORDS-NATIVE-ATTACHMENT-DRIVER', 'error',
                                   'The guest did not preserve any native procedure results')
                vm.ssh('touch ~/cords-desktop/stop')
        desktop.wait(timeout=960)
        results.record('CORDS-REMEDIATION-DESKTOP-EXIT', 'pass' if desktop.returncode == 0 else 'error',
                       f'Desktop launcher exit {desktop.returncode}')
    except (OSError, RuntimeError, subprocess.SubprocessError) as error:
        results.record('CORDS-REMEDIATION-DESKTOP-INFRA', 'error', type(error).__name__)
    finally:
        if desktop is not None and desktop.poll() is None:
            desktop.terminate()
            desktop.wait(timeout=15)
        try:
            if vm is not None:
                if vm.ip and not attachment_smoke:
                    diagnostics = run / 'private-desktop-logs'
                    diagnostics.mkdir(exist_ok=True, mode=0o700)
                    scp = ['scp', *vm.ssh_argv('')[1:-2]]
                    try:
                        subprocess.run([*scp, f'testuser@{vm.ip}:cords-desktop/*.log', diagnostics],
                                       check=False, timeout=30)
                    except (OSError, subprocess.TimeoutExpired) as error:
                        results.record('CORDS-REMEDIATION-DESKTOP-LOGS', 'error', type(error).__name__)
                vm.stop_collect()
        finally:
            server.close()
            if attachment_smoke:
                for key in server.ca.parent.glob('*.key'):
                    key.unlink()
    return 2 if any(case['state'] in ('error', 'fail') for case in results.cases) else 0


if __name__ == '__main__':
    os.umask(0o077)
    raise SystemExit(main())
