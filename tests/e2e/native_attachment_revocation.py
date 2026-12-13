"""Apply channel overrides through the packaged UI during delayed transfers."""

import subprocess
import time

from native_attachment_recovery import host, submit_text, verify_draft


def prepare_override(ui, owner, route, capability):
    ui.select_channel(owner, route, administrator=True)
    owner.click_at(180, 68)
    owner.click('Server settings')
    owner.click('Channels', '205x535+0+96')
    owner.click('Load channel permissions')
    owner.locate('Channel role overrides')
    owner.click('$admin', '740x65+244+260')
    owner.click('$default')
    _, row = owner.locate(capability, '170x345+235+225')
    owner.click_at(420, row)
    owner.click('Deny')
    owner.locate('Deny', f'116x36+359+{row - 18}')
    _, send_row = owner.locate('Send messages', '170x345+235+225')
    return 352, send_row + 41


def close_settings(owner):
    owner.activate()
    try:
        owner.point(*owner.locate('Close', '215x70+860+30', timeout=3))
        owner.xdo('click', '1')
    except RuntimeError:
        owner.locate('Text channels', '230x280+78+42')


def apply_override(owner, button):
    owner.activate()
    owner.click_at(*button)


def wait_restore(owner):
    owner.click('Restore inheritance')
    close_settings(owner)


def record_failure(ui, procedure, error):
    ui.record(procedure, 'fail', str(error) if isinstance(error, RuntimeError) else type(error).__name__)


def exercise(ui, windows):
    owner, sender, recipient = windows
    source = ui.FIXTURES / 'revocation-fixture.txt'
    source.write_bytes(b'Synthetic active revocation content\n' * 82000)
    control_route = 'transfer-control'
    ui.create_channel(owner, control_route, True)
    failed = False
    for mode, number in (('public', 20), ('mls', 22)):
        route = 'transfer-revocation-' + mode
        accepted = f'Authorized attachment after {mode} restoration'
        upload = f'CORDS-NATIVE-ATTACHMENT-{number:03d}'
        download = f'CORDS-NATIVE-ATTACHMENT-{number + 1:03d}'
        try:
            ui.create_channel(owner, route, mode == 'public')
            if mode == 'mls':
                ui.enroll_mls_devices(windows, route)
            initial = host('snapshot', route=route)
            if mode == 'mls' and initial['members'] < 3:
                raise RuntimeError('The encrypted fixture did not enroll all three devices')
        except (RuntimeError, OSError, subprocess.SubprocessError) as error:
            failed = True
            record_failure(ui, upload, error)
            ui.record(download, 'unavailable', 'Native fixture channel did not become ready')
            continue

        try:
            draft = f'Independent control draft for {mode}'
            ui.select_channel(sender, control_route)
            submit_text(sender, draft, send=False)
            apply = prepare_override(ui, owner, route, 'Send messages')
            ui.select_channel(sender, route)
            host('watch-attachments')
            ui.submit_attachment(sender, source, 'Upload interrupted by Send revocation')
            host('attachment-status', method='PUT', status='2xx')
            apply_override(owner, apply)
            host('attachment-status', method='PUT', status='403')
            sender.activate()
            sender.locate('403', timeout=30)
            sender.locate(source.name, '730x240+325+500')
            (ui.EVIDENCE / f'{mode}-revoked-upload.png').write_bytes(sender.capture())
            denied = host('snapshot', route=route)
            if (denied['events'], denied['associations']) != (initial['events'], initial['associations']):
                raise RuntimeError('Revoked upload produced an event or association')
            ui.select_channel(sender, control_route)
            verify_draft(ui, sender, draft)
            sender.key('Return')
            ui.select_channel(recipient, control_route)
            recipient.locate(draft, timeout=30)
            owner.activate()
            wait_restore(owner)
            ui.select_channel(sender, route)
            sender.click_at(550, sender.geometry(sender.main)[1] - 62)
            sender.key('ctrl+a')
            sender.enter(accepted)
            sender.key('Return')
            ui.select_channel(recipient, route)
            recipient.locate(accepted, timeout=100)
            restored = host('snapshot', route=route)
            if (restored['events'] - initial['events'], restored['associations'] - initial['associations']) != (1, 1):
                raise RuntimeError('Restored submission did not create exactly one event and association')
            ui.record(upload, 'pass', 'Observed an accepted chunk, live Send revocation, HTTP 403 on a later chunk, retained draft, and one authorized explicit retry')
        except (RuntimeError, OSError, subprocess.SubprocessError) as error:
            failed = True
            record_failure(ui, upload, error)
            try:
                close_settings(owner)
                ui.select_channel(owner, route, administrator=True)
                ui.submit_attachment(owner, source, accepted)
                ui.select_channel(recipient, route)
                recipient.locate(accepted, timeout=100)
                restored = host('snapshot', route=route)
            except (RuntimeError, OSError, subprocess.SubprocessError):
                ui.record(download, 'unavailable', 'An independent owner attachment did not become available for Read revocation')
                continue

        try:
            apply = prepare_override(ui, owner, route, 'Read messages')
            ui.select_channel(recipient, route)
            destination = ui.DESTINATIONS / f'{mode}-revoked-download.txt'
            ui.prepare_save_dialog(recipient, source.name, destination)
            host('watch-attachments')
            recipient.click('Save')
            recipient.locate('Downloading attachment')
            host('attachment-status', method='GET', status='2xx')
            apply_override(owner, apply)
            host('attachment-status', method='GET', status='403')
            recipient.activate()
            recipient.locate('403', timeout=30)
            if destination.exists() or list(ui.DESTINATIONS.glob('.cords-download-*')):
                raise RuntimeError('Revoked download left a destination or named publication file')
            (ui.EVIDENCE / f'{mode}-revoked-download.png').write_bytes(recipient.capture())
            close_settings(owner)
            ui.select_channel(owner, route, administrator=True)
            control = ui.DESTINATIONS / f'{mode}-authorized-recipient.txt'
            ui.save_file(owner, source.name, control, timeout=80)
            ui.record_digest(route, 0, source, control)
            if mode == 'mls':
                deadline = time.monotonic() + 45
                after = host('snapshot', route=route)
                while (after['commits'] <= restored['commits'] or after['members'] != 1) and time.monotonic() < deadline:
                    time.sleep(2)
                    after = host('snapshot', route=route)
                if after['commits'] <= restored['commits'] or after['members'] != 1:
                    raise RuntimeError('The current MLS roster did not converge on the remaining authorized owner')
            ui.record(download, 'pass', 'Observed a successful response followed by HTTP 403 under live Read revocation, no publication, and verified delivery to the unaffected owner')
        except (RuntimeError, OSError, subprocess.SubprocessError) as error:
            failed = True
            record_failure(ui, download, error)
    return int(failed)
