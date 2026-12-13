"""Exercise native outgoing recovery with the test relay's controlled faults."""

import json
import subprocess
import sys
import time


def host(operation, **arguments):
    print(json.dumps({'operation': operation, **arguments}), flush=True)
    result = json.loads(sys.stdin.readline())
    if not result['ok']:
        raise RuntimeError(f'Fixture control {operation} failed: {result["error"]}')
    return result['observed']


def submit_text(window, text, *, send=True):
    window.click_at(550, window.geometry(window.main)[1] - 62)
    window.enter(text)
    if send:
        window.key('Return')


def verify_draft(ui, window, draft):
    window.click_at(550, window.geometry(window.main)[1] - 62)
    window.key('ctrl+a')
    window.key('ctrl+c')
    time.sleep(0.2)
    visible = ui.execute('xclip', '-selection', 'clipboard', '-o').decode()
    window.key('End')
    if visible != draft:
        raise RuntimeError('The active composer did not retain the independent draft')


def exercise(ui, windows, source, password):
    owner, member, peer = windows
    routes = (
        ('CORDS-NATIVE-OUTGOING-006', 'recovery-before', 'before', False, False),
        ('CORDS-NATIVE-OUTGOING-007', 'recovery-after', 'after', True, False),
        ('CORDS-NATIVE-ATTACHMENT-017', 'recovery-sealed', 'before', True, True),
        ('CORDS-NATIVE-ATTACHMENT-018', 'recovery-accepted', 'after', True, True),
    )
    failed = False
    attachment_ready = False
    for procedure, route, mode, attachment, abrupt in routes:
        marker = f'Native submission for {route}'
        draft = 'New independent draft after interruption'
        try:
            ui.create_channel(owner, route, True)
            ui.select_channel(member, route)
            host('arm', route=route, mode=mode)
            if attachment:
                ui.submit_attachment(member, source, marker)
            else:
                submit_text(member, marker)
            boundary = host('boundary', route=route)
            expected = (int(mode == 'after'), int(attachment), int(attachment and mode == 'after'))
            if (boundary['events'], boundary['sealed'], boundary['associations']) != expected:
                raise RuntimeError('Relay counts did not match the deliberately interrupted submission boundary')
            if abrupt:
                member = ui.restart_member(member, abrupt=True)
                host('release')
                ui.unlock_identity(member, 'Alpha', password)
                ui.select_channel(member, route)
            else:
                member.locate('Transmission outcome unknown', timeout=30)
                member.locate(f'Message #{route}', '555x68+445+665')
                submit_text(member, draft, send=False)
                if mode == 'after':
                    ui.select_channel(peer, route)
                    peer.locate(marker, timeout=35)
                host('release')
            ui.select_channel(peer, route)
            peer.locate(marker, timeout=100)
            ui.select_channel(member, route)
            member.locate('Accepted by server', timeout=100)
            if abrupt:
                member.locate(f'Message #{route}', '555x68+445+665')
            else:
                verify_draft(ui, member, draft)
            settled = host('snapshot', route=route)
            if (settled['events'], settled['associations']) != (1, int(attachment)):
                raise RuntimeError('Reconciliation did not produce exactly one event and the expected association count')
            if attachment:
                ui.select_channel(peer, route)
                destination = ui.DESTINATIONS / f'{route}.txt'
                ui.save_file(peer, source.name, destination, timeout=80)
                ui.record_digest(route, 2, source, destination)
                if route == 'recovery-accepted':
                    attachment_ready = True
            ui.record(procedure, 'pass', 'Verified the relay interruption, one reconciled event, expected attachment association, and independent recipient observation')
        except (RuntimeError, OSError, subprocess.SubprocessError) as error:
            failed = True
            ui.record(procedure, 'fail', str(error) if isinstance(error, RuntimeError) else type(error).__name__)
        finally:
            host('release')

    procedure = 'CORDS-NATIVE-ATTACHMENT-019'
    if not attachment_ready:
        ui.record(procedure, 'unavailable', 'A verified accepted attachment was unavailable for the packaged restart procedure')
        return 1
    try:
        route = 'recovery-accepted'
        ui.select_channel(peer, route)
        destination = ui.DESTINATIONS / 'native-server-restart.txt'
        ui.prepare_save_dialog(peer, source.name, destination)
        peer.click('Save')
        peer.locate('Downloading attachment')
        host('restart')
        if not destination.exists():
            # A read may finish before the restart closes its connection. Give
            # the active operation time to complete or display its failure.
            try:
                peer.locate('Attachment saved', timeout=22)
            except RuntimeError:
                peer.locate(f'Save {source.name}')
        if not destination.exists():
            ui.save_file(peer, source.name, destination, timeout=80)
        ui.record_digest(route, 2, source, destination)
        ui.select_channel(owner, route, administrator=True)
        submit_text(owner, 'Ordinary text after native server restart')
        peer.activate()
        peer.locate('Ordinary text after native server restart', timeout=90)
        settled = host('snapshot', route=route)
        if (settled['events'], settled['associations']) != (2, 1):
            raise RuntimeError('Server restart changed the accepted attachment or duplicated an event')
        ui.record(procedure, 'pass', 'Restarted the server during a packaged download, verified the accepted file, and observed ordinary text with original association intact')
    except (RuntimeError, OSError, subprocess.SubprocessError) as error:
        failed = True
        ui.record(procedure, 'fail', str(error) if isinstance(error, RuntimeError) else type(error).__name__)
    return int(failed)
