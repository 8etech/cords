"""Coordinate fixed, run-local native fault procedures over the existing SSH pipe."""

import json
import re
import select
import subprocess
import time

from host import output, wait


ROUTES = {'recovery-before', 'recovery-after', 'recovery-sealed', 'recovery-accepted'}
AUTHORIZATION_ROUTES = {'transfer-revocation-public', 'transfer-revocation-mls'}


def route_snapshot(server, route):
    if route not in ROUTES | AUTHORIZATION_ROUTES:
        raise ValueError('Unexpected synthetic route')
    sql = ("SELECT id, (SELECT COUNT(*) FROM route_events WHERE route_id = channels.id), "
           "(SELECT COUNT(*) FROM attachment_reservations WHERE route_id = channels.id AND sealed_at IS NOT NULL), "
           "(SELECT COUNT(*) FROM attachment_reservations WHERE route_id = channels.id AND associated_at IS NOT NULL), "
           "(SELECT COUNT(*) FROM route_events WHERE route_id = channels.id AND envelope::jsonb->>'content_encoding' = 'mls.commit'), "
           "(SELECT COUNT(*) FROM channel_members WHERE channel_id = channels.id AND active) "
           f"FROM channels WHERE name = '{route}'")
    values = output('docker', 'exec', '-u', 'postgres', server.name + '-postgres', 'psql',
                    '-XAt', '-U', 'cords', '-d', 'cords', '-c', sql).strip().split('|')
    if len(values) != 6 or not re.fullmatch('[a-zA-Z0-9_-]+', values[0]):
        raise RuntimeError('Synthetic route did not resolve to one stable ID')
    return dict(route_id=values[0], events=int(values[1]), sealed=int(values[2]), associations=int(values[3]),
                commits=int(values[4]), members=int(values[5]))


def run_native_recovery(vm, server, command, configuration, timeout=720):
    fault = server.ca.parent / 'event-fault'
    proxy_log = server.run / 'tls-proxy.log'
    evidence = server.run / 'native-host-faults.jsonl'
    offset = 0
    attachment_offset = 0
    mode = None

    def observed_fault():
        with proxy_log.open() as stream:
            stream.seek(offset)
            recent = stream.read().splitlines()
        if mode == 'before':
            return any(line == 'event fault: request not forwarded' for line in recent)
        return any(re.fullmatch(r'event fault: response withheld, HTTP status 2\d\d', line) for line in recent)

    def handle(request):
        nonlocal offset, mode, attachment_offset
        operation = request['operation']
        if operation == 'arm':
            if mode is not None or request.get('mode') not in ('before', 'after'):
                raise ValueError('Unexpected fault arm request')
            baseline = route_snapshot(server, request['route'])
            if (baseline['events'], baseline['sealed'], baseline['associations']) != (0, 0, 0):
                raise RuntimeError('Fault procedure requires an empty route')
            selected = request['mode']
            offset = proxy_log.stat().st_size
            fault.write_text(f'{selected} {baseline["route_id"]}\n')
            mode = selected
            return baseline
        if operation == 'boundary':
            if mode is None:
                raise RuntimeError('No event fault armed')
            wait(observed_fault, 80, 'Native relay request boundary')
            return route_snapshot(server, request['route']) | {'fault': mode}
        if operation == 'release':
            fault.unlink(missing_ok=True)
            mode = None
            return {}
        if operation == 'snapshot':
            return route_snapshot(server, request['route'])
        if operation == 'watch-attachments':
            attachment_offset = proxy_log.stat().st_size
            return {}
        if operation == 'attachment-status':
            method, status = request['method'], request['status']
            if method not in ('GET', 'PUT') or status not in ('2xx', '403'):
                raise ValueError('Unexpected attachment status assertion')

            def observed_attachment():
                with proxy_log.open() as stream:
                    stream.seek(attachment_offset)
                    statuses = stream.read().splitlines()
                code = r'2\d\d' if status == '2xx' else '403'
                return next((line for line in statuses if re.fullmatch(f'attachment fixture: {method} {code}', line)), '')

            wait(observed_attachment, 45, 'Native attachment response status')
            return {'response': observed_attachment()}
        if operation == 'restart':
            server.lifecycle('restart')
            wait(server.ready, 90, 'Native fixture server restart')
            return {'ready': True}
        raise ValueError('Unexpected native fault control operation')

    with subprocess.Popen(vm.ssh_argv(command), stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as child:
        def reply(payload):
            child.stdin.write(json.dumps(payload) + '\n')
            child.stdin.flush()

        deadline = time.monotonic() + timeout
        reply(configuration)
        try:
            while time.monotonic() < deadline:
                remaining = deadline - time.monotonic()
                if not select.select([child.stdout], [], [], min(remaining, 1))[0]:
                    continue
                line = child.stdout.readline()
                if not line:
                    break
                request = json.loads(line)
                try:
                    result = {'ok': True, 'observed': handle(request)}
                except (RuntimeError, ValueError, KeyError, OSError, subprocess.SubprocessError) as error:
                    result = {'ok': False, 'error': type(error).__name__}
                with evidence.open('a', encoding='utf-8') as log:
                    log.write(json.dumps({'request': request, 'result': result}) + '\n')
                reply(result)
            status = child.wait(timeout=max(1, deadline - time.monotonic()))
            if status:
                raise subprocess.CalledProcessError(status, 'native recovery driver')
        finally:
            fault.unlink(missing_ok=True)
            if child.poll() is None:
                child.terminate()
                child.wait(timeout=15)
