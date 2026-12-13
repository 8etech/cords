"""Exercise the packaged Cords client on a dedicated private X11 VM."""

import csv
import hashlib
import io
import json
import os
from pathlib import Path
import re
import secrets
import signal
import subprocess
import sys
import threading
import time


HOME = Path.home()
DESKTOP = HOME / 'cords-desktop'
EVIDENCE = HOME / 'native-attachment'
DESTINATIONS = HOME / 'Destinations'
FIXTURES = HOME / 'Fixtures'


def execute(*args, data=None):
    return subprocess.run([str(arg) for arg in args], input=data, check=True,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE).stdout


def normalize(text):
    return re.sub('[^a-z0-9]', '', text.lower())


class Window:
    def __init__(self, pid):
        self.pid = pid
        windows = self.xdo('search', '--onlyvisible', '--pid', pid).split()
        self.main = max(windows, key=lambda window: self.geometry(window)[0])
        self.activate()

    def xdo(self, *args, data=None):
        return execute('xdotool', *args, data=data).decode().strip()

    def geometry(self, window):
        geometry = dict(line.split('=', 1) for line in
                        self.xdo('getwindowgeometry', '--shell', window).splitlines())
        return int(geometry['WIDTH']), int(geometry['HEIGHT'])

    def activate(self):
        self.xdo('windowactivate', '--sync', self.main)

    def active(self):
        window = self.xdo('getactivewindow')
        if self.xdo('getwindowpid', window) != self.pid:
            raise RuntimeError('Active window does not belong to the expected packaged client')
        return window

    def capture(self):
        return execute('import', '-window', self.active(), 'png:-')

    def locate(self, label, region=None, timeout=20):
        query = normalize(label)
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            screenshot = self.capture()
            crop = ('-crop', region, '+repage') if region else ()
            processed = execute('convert', 'png:-', *crop, '-colorspace', 'gray',
                                '-resize', '160%', 'png:-', data=screenshot)
            tsv = execute('tesseract', 'stdin', 'stdout', '--psm', '11', 'tsv',
                          data=processed).decode()
            lines = {}
            for word in csv.DictReader(io.StringIO(tsv), delimiter='\t'):
                if word['level'] == '5' and normalize(word['text']):
                    line = tuple(word[name] for name in ('block_num', 'par_num', 'line_num'))
                    lines.setdefault(line, []).append(word)
            for words in lines.values():
                for start in range(len(words)):
                    for end_word in range(start, len(words)):
                        found = normalize(''.join(word['text'] for word in words[start:end_word + 1]))
                        if found == query:
                            first, last = words[start], words[end_word]
                            x = (int(first['left']) + int(last['left']) + int(last['width'])) / 3.2
                            y = (int(first['top']) + int(first['height']) / 2) / 1.6
                            if region:
                                _, left, top = region.split('+')
                                x += int(left)
                                y += int(top)
                            return round(x), round(y)
                        if not query.startswith(found):
                            break
            time.sleep(0.3)
        raise RuntimeError('Visible control or message was not found: ' + label)

    def point(self, x, y):
        self.xdo('mousemove', '--window', self.active(), x, y)

    def click(self, label, region=None, times=1):
        self.point(*self.locate(label, region=region))
        self.xdo('click', '--repeat', times, '1')

    def click_at(self, x, y):
        self.point(x, y)
        self.xdo('click', '1')

    def key(self, key):
        self.active()
        self.xdo('key', '--clearmodifiers', key)

    def dialog(self, title):
        end = time.monotonic() + 4
        while time.monotonic() < end:
            if title in self.xdo('getwindowname', self.active()):
                return
            time.sleep(0.2)
        self.locate(title)

    def enter(self, value, confidential=False):
        active = self.active()
        data = value.encode('utf-8')
        if confidential:
            execute('bash', HOME / 'isolated-desktop-input.sh', DESKTOP, self.pid, active,
                    data=data)
        else:
            self.xdo('type', '--clearmodifiers', '--file', '-', data=data)


def record(procedure, state, detail):
    with (EVIDENCE / 'native-results.jsonl').open('a', encoding='utf-8') as output:
        output.write(json.dumps(dict(procedure=procedure, state=state, detail=detail)) + '\n')


def record_digest(channel, member, source, destination):
    with source.open('rb') as expected, destination.open('rb') as observed:
        wanted = hashlib.file_digest(expected, 'sha256').hexdigest()
        actual = hashlib.file_digest(observed, 'sha256').hexdigest()
    data = dict(channel=channel, member=member, fixture=source.name, destination=str(destination),
                expected=wanted, observed=actual, expected_bytes=source.stat().st_size,
                observed_bytes=destination.stat().st_size)
    with (EVIDENCE / 'verified-downloads.jsonl').open('a', encoding='utf-8') as output:
        output.write(json.dumps(data) + '\n')
    if wanted != actual or data['expected_bytes'] != data['observed_bytes']:
        raise RuntimeError('Downloaded bytes did not match the synthetic source')


def create_identity(window, name):
    window.activate()
    window.locate('Which account are you using?')
    window.click('Add new')
    _, heading = window.locate('Create a local identity')
    if name == 'Owner':
        (EVIDENCE / 'empty-account-form.png').write_bytes(window.capture())
    # The picker focuses the nickname field when it opens. Its placeholder may
    # have a caret through the first word, so use the observed form heading.
    window.click_at(540, heading + 44)
    window.enter(name)
    password = secrets.token_urlsafe(28)
    window.click_at(540, heading + 92)
    window.enter(password, confidential=True)
    window.click_at(540, heading + 140)
    window.enter(password, confidential=True)
    # The password field handles Enter by invoking the guarded form submit.
    window.click_at(540, heading + 92)
    window.key('Return')
    window.locate('Choose a conversation', timeout=45)
    return password


def connect(window, origin):
    window.activate()
    window.locate('Choose a conversation')
    window.click_at(36, 686)
    _, heading = window.locate('Connect to a Cords server')
    window.click_at(460, heading + 174)
    window.key('ctrl+a')
    window.enter(origin)
    window.key('Tab')
    window.key('space')


def create_channel(owner, name, public):
    owner.activate()
    _, y = owner.locate('Text channels', '230x280+78+42')
    owner.click_at(284, y)
    owner.locate('Create channel')
    x, y = owner.locate('Public: messages readable by the server')
    owner.click_at(x, y - 45)
    owner.enter(name)
    owner.key('Tab')
    if public:
        owner.key('space')
    owner.key('Tab')
    owner.key('space')
    time.sleep(1)


def select_channel(window, name, administrator=False):
    window.activate()
    x, y = 155, 117
    window.click_at(x, y)
    window.key('ctrl+a')
    window.enter(name)
    time.sleep(0.3)
    window.click_at(155, y + (92 if administrator else 69))
    window.click_at(x, y)
    window.key('ctrl+a')
    window.key('BackSpace')


def enroll_mls_devices(windows, channel):
    owner, *members = windows
    devices = []
    for member in members:
        member.activate()
        member.click_at(280, 721)
        member.locate('Account settings')
        member.click('Identity', '220x570+0+81')
        x, y = member.locate('Publish fresh KeyPackage')
        member.click_at(x, y - 49)
        member.key('ctrl+a')
        member.key('ctrl+c')
        device = execute('xclip', '-selection', 'clipboard', '-o').decode().strip()
        if not re.fullmatch(r'[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}', device):
            raise RuntimeError('The selected identity control did not yield a public device fingerprint')
        devices.append(device)
        member.click_at(x, y)
        member.locate('KeyPackage published')
        member.key('Escape')
    select_channel(owner, channel, administrator=True)
    owner.click_at(180, 68)
    owner.click('Server settings')
    owner.click('Channels', '205x535+0+96')
    owner.locate('Channel lifecycle and encrypted roster')
    x, y = owner.locate('Exact authorized device ID')
    for device in devices:
        owner.click_at(x, y)
        owner.key('ctrl+a')
        owner.enter(device)
        owner.key('Tab')
        owner.key('space')
        time.sleep(3)
    owner.key('Escape')


def choose_file(window, name):
    window.click('Attach files')
    window.dialog('Choose attachments')
    window.click('Home', region='125x46+20+82')
    window.click(FIXTURES.name, region='410x315+157+88', times=2)
    window.click(name, times=2)
    window.locate(name, '730x240+325+500')


def fallback_home(window):
    try:
        window.point(*window.locate('Home', region='125x46+20+82', timeout=3))
        window.xdo('click', '1')
    except RuntimeError:
        active = window.active()
        if window.geometry(active) != (600, 508) or 'Save attachment' not in window.xdo('getwindowname', active):
            raise
        # The current Qt fallback uses white text on the selected shortcut.
        # The fixed shortcut is used only on the verified fallback window.
        window.click_at(80, 102)
    window.locate(HOME.name, region='445x65+120+10')


def prepare_save_dialog(window, name, destination, *, filename=None):
    window.click('Save ' + name)
    window.dialog('Save attachment')
    # Qt's Linux fallback dialog presents a filename field and uses the same
    # save contract as a platform dialog supplied by a desktop environment.
    if destination.parent == HOME:
        fallback_home(window)
    elif destination.parent == HOME / 'Downloads':
        window.click('Downloads', region='125x45+20+161')
        window.locate('Downloads', region='445x65+120+10')
    else:
        fallback_home(window)
        window.click(DESTINATIONS.name, region='410x315+157+88', times=2)
        window.locate(DESTINATIONS.name, region='445x65+120+10')
        if destination.parent != DESTINATIONS:
            window.click(destination.parent.name, region='410x333+157+70', times=2)
            window.locate(destination.parent.name, region='445x65+120+10')
    x, y = window.locate('File name')
    window.click_at(x + 85, y)
    window.key('ctrl+a')
    def copy_for_dialog(text):
        subprocess.run(['xclip', '-selection', 'clipboard', '-i', '-silent'],
                       input=text.encode(), stdout=subprocess.DEVNULL,
                       stderr=subprocess.DEVNULL, check=True, timeout=5)

    expected_filename = destination.name if filename is None else filename
    copy_for_dialog(expected_filename)
    window.key('ctrl+v')
    window.key('ctrl+a')
    copy_for_dialog('Unchanged')
    window.key('ctrl+c')
    time.sleep(0.15)
    observed = execute('xclip', '-selection', 'clipboard', '-o').decode()
    if observed != expected_filename:
        raise RuntimeError('Save dialog did not retain the exact synthetic filename input')


def save_file(window, name, destination, *, timeout=45):
    prepare_save_dialog(window, name, destination)
    if destination.exists():
        raise RuntimeError('Synthetic destination already exists before saving')
    (EVIDENCE / (destination.name + '-selected.png')).write_bytes(window.capture())
    trace_file = EVIDENCE / 'synthetic-save-trace.txt'
    # Only trace pathname-related calls in the synthetic VM. Keep unrelated
    # paths in memory and publish only the relevant lines.
    with subprocess.Popen(
        ['sudo', '-n', 'strace', '-f', '-qq', '-s', '256', '-e',
         'trace=%file,fsync,fdatasync', '-p', window.pid],
        stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, start_new_session=True,
    ) as trace:
        retained = []

        def collect_trace():
            for raw in trace.stderr:
                line = raw.decode(errors='replace')
                if str(DESTINATIONS) in line or '.cords-download-' in line or 'fsync(' in line:
                    retained.append(line)

        # A full pipe can pause the tracer and the GUI it is observing.
        collector = threading.Thread(target=collect_trace, daemon=True)
        collector.start()
        try:
            time.sleep(0.25)
            if trace.poll() is not None:
                raise RuntimeError('Synthetic save tracing could not attach')
            window.click('Save')
            window.locate('Attachment saved', timeout=timeout)
        finally:
            if trace.poll() is None:
                execute('sudo', '-n', 'kill', '-INT', '--', '-' + str(trace.pid))
            trace.wait(timeout=8)
            collector.join(timeout=2)
            if collector.is_alive():
                raise RuntimeError('Synthetic save tracing did not stop')
            with trace_file.open('a', encoding='utf-8') as output:
                output.write(f'Expected destination: {destination}\n')
                output.writelines(retained)
    if not destination.is_file():
        raise RuntimeError('Save completed without a file at the verified synthetic destination')


def publication_probe(member, fixture, resume=False):
    select_channel(member, 'public-files')
    text = DESTINATIONS / 'verified résumé.txt'
    if not resume or not text.exists():
        save_file(member, fixture.name, text)
    record_digest('public-files', 1, fixture, text)

    cancelled = DESTINATIONS / 'cancelled.txt'
    prepare_save_dialog(member, fixture.name, cancelled)
    member.key('Escape')
    time.sleep(0.3)
    if cancelled.exists():
        raise RuntimeError('Cancelling the save dialog published a file')

    read_only = DESTINATIONS / 'ReadOnly'
    read_only.mkdir(mode=0o500, exist_ok=True)
    rejected = read_only / 'denied.txt'
    prepare_save_dialog(member, fixture.name, rejected)
    member.click('Save')
    member.locate('Cannot open private staging in the selected folder')
    if rejected.exists():
        raise RuntimeError('Unwritable destination unexpectedly contains a file')


def download_cancel_probe(member, fixture):
    interrupted = DESTINATIONS / 'cancelled-download.txt'
    prepare_save_dialog(member, fixture.name, interrupted)
    member.click('Save')
    member.locate('Downloading attachment')
    member.click('Cancel transfer')
    member.locate('Download cancelled')
    if interrupted.exists():
        raise RuntimeError('The cancelled download published a file')
    save_file(member, fixture.name, interrupted)
    record_digest('public-files', 1, fixture, interrupted)


def exercise_route(windows, name, files, removed=None, submit=True):
    owner, *members = windows
    body = 'Packaged public transfer' if len(files) > 1 else 'Packaged encrypted transfer'
    if submit:
        select_channel(owner, name, administrator=True)
        if removed:
            choose_file(owner, removed.name)
            owner.click('Remove', '730x240+325+500')
            owner.locate('Attach files')
        for source in files:
            choose_file(owner, source.name)
        owner.click_at(550, owner.geometry(owner.main)[1] - 62)
        owner.enter(body)
        owner.key('Return')
        owner.locate('Accepted by server', timeout=50)
    for number, member in enumerate(members, 1):
        select_channel(member, name)
        member.locate(body, timeout=60)
        for source in files:
            destination = DESTINATIONS / f'{name}-{number}-{source.name}'
            save_file(member, source.name, destination, timeout=80)
            record_digest(name, number, source, destination)
        (EVIDENCE / f'{name}-member-{number}.png').write_bytes(member.capture())


def scheduling_probe(windows, fixture):
    owner, member, _ = windows
    create_channel(owner, 'transfercontrol', True)
    select_channel(owner, 'public-files', administrator=True)
    choose_file(owner, fixture.name)
    owner.click_at(550, owner.geometry(owner.main)[1] - 62)
    owner.enter('Attachment upload with independent navigation')
    owner.key('Return')
    owner.locate('Uploading attachments')
    owner.click('Cancel transfer')
    owner.locate('Upload cancelled')
    owner.locate(fixture.name, '730x240+325+500')
    owner.click_at(550, owner.geometry(owner.main)[1] - 62)
    owner.key('Return')
    owner.locate('Uploading attachments')
    select_channel(owner, 'transfercontrol', administrator=True)
    owner.locate('Uploading attachments')
    owner.click_at(550, owner.geometry(owner.main)[1] - 62)
    owner.enter('Unrelated text during upload')
    owner.key('Return')
    select_channel(member, 'transfercontrol')
    member.locate('Unrelated text during upload', timeout=40)
    select_channel(owner, 'public-files', administrator=True)
    owner.locate('Attachment upload with independent navigation', timeout=40)


def filesystem_edge_cases(windows, fixture, *, cases=range(6, 11), resume=False):
    owner, member, _ = windows
    if not resume:
        create_channel(owner, 'saveedgecases', True)
        select_channel(owner, 'saveedgecases', administrator=True)
        choose_file(owner, fixture.name)
        owner.click_at(550, owner.geometry(owner.main)[1] - 62)
        owner.enter('Synthetic filesystem edge cases')
        owner.key('Return')
    select_channel(member, 'saveedgecases')
    member.locate('Synthetic filesystem edge cases', timeout=45)

    def standard_folders():
        (HOME / 'Downloads').mkdir(mode=0o700, exist_ok=True)
        for folder in (HOME, HOME / 'Downloads'):
            destination = folder / 'cords-verified.txt'
            save_file(member, fixture.name, destination)
            record_digest('saveedgecases', 1, fixture, destination)

    def no_overwrite():
        destination = DESTINATIONS / 'existing.txt'
        sentinel = b'Keep the pre-existing local file'
        destination.write_bytes(sentinel)
        prepare_save_dialog(member, fixture.name, destination)
        member.click('Save')
        try:
            member.locate('Overwrite file', region='225x159+188+168', timeout=5)
        except RuntimeError:
            pass
        else:
            # This prompt is embedded inside the Qt fallback window. Confirm
            # only within the recognized prompt, under the verified client PID.
            active = member.active()
            if member.geometry(active) != (600, 508) or 'Save attachment' not in member.xdo('getwindowname', active):
                raise RuntimeError('Unrecognized overwrite confirmation window')
            member.click('Yes', region='100x49+199+270')
        member.locate('A file already exists at the selected destination', timeout=40)
        if destination.read_bytes() != sentinel:
            raise RuntimeError('Save changed the pre-existing file')
        (EVIDENCE / 'existing-destination-refused.png').write_bytes(member.capture())

    def removed_folder():
        directory = DESTINATIONS / 'Vanished'
        directory.mkdir(mode=0o700, exist_ok=True)
        destination = directory / 'missing.txt'
        prepare_save_dialog(member, fixture.name, destination)
        directory.rmdir()
        member.click('Save')
        member.locate('Cannot open private staging in the selected folder')
        if destination.exists():
            raise RuntimeError('Save published a file in the disappeared folder')
        (EVIDENCE / 'removed-destination-refused.png').write_bytes(member.capture())

    def full_filesystem():
        directory = DESTINATIONS / 'Small Disk'
        directory.mkdir(mode=0o700, exist_ok=True)
        execute('sudo', '-n', 'mount', '-t', 'tmpfs', '-o',
                f'size=128K,uid={os.getuid()},gid={os.getgid()},mode=0700', 'tmpfs', directory)
        try:
            destination = directory / 'full.txt'
            prepare_save_dialog(member, fixture.name, destination)
            member.click('Save')
            member.locate('No space left on device', timeout=40)
            if destination.exists():
                raise RuntimeError('A destination appeared after disk exhaustion')
        finally:
            execute('sudo', '-n', 'umount', directory)

    failed = False
    procedures = ((6, lambda: download_cancel_probe(member, fixture)), (7, standard_folders),
                  (8, no_overwrite), (9, removed_folder), (10, full_filesystem))
    for number, procedure in procedures:
        if number not in cases:
            continue
        case_id = f'CORDS-NATIVE-ATTACHMENT-{number:03d}'
        try:
            procedure()
            record(case_id, 'pass', {
                6: 'Cancelled an active download and verified the saved retry',
                7: 'Verified exact paths, size and SHA-256 in Home and Downloads',
                8: 'Verified that saving did not replace an existing file',
                9: 'Verified that a removed destination directory prevented publication',
                10: 'Verified that disk exhaustion did not publish a file',
            }[number])
        except (RuntimeError, OSError, subprocess.SubprocessError) as error:
            failed = True
            record(case_id, 'fail', str(error) if isinstance(error, RuntimeError) else type(error).__name__)
            screenshot = f'{case_id}-diagnostic.png' if resume else f'{case_id}.png'
            (EVIDENCE / screenshot).write_bytes(member.capture())
            for _ in range(2):
                if member.active() == str(int(member.main)):
                    break
                member.key('Escape')
                time.sleep(0.2)
    return int(failed)


def unlock_identity(window, name, password):
    window.locate('Which account are you using?')
    window.click(name)
    window.locate('Remove selected account from this device')
    _, back = window.locate('Back to identities')
    window.click_at(540, back - 96)
    window.enter(password, confidential=True)
    window.key('Return')


def arm_member_crash(member):
    expected = (HOME / 'cords-package/bin/Cords').resolve()
    if Path(f'/proc/{member.pid}/exe').resolve() != expected:
        raise RuntimeError('The active member is not the verified packaged executable')
    member.active()
    (DESKTOP / 'restart-member').write_text(f'SIGKILL {member.pid}\n', encoding='ascii')


def wait_member_restart(member, *, abrupt=False):
    deadline = time.monotonic() + 35
    while time.monotonic() < deadline:
        pid = execute('bash', '-c', 'source "$HOME/cords-desktop/control.env"; printf %s "$MEMBER_PID"').decode()
        if pid != member.pid:
            if abrupt:
                receipt = f'SIGKILL {member.pid} 137'
                statuses = (DESKTOP / 'member-crash-receipts.txt').read_text().splitlines()
                if receipt not in statuses:
                    raise RuntimeError('Launcher did not confirm the expected native SIGKILL')
                (EVIDENCE / 'native-faults.txt').write_text('\n'.join(statuses) + '\n')
            return Window(pid)
        time.sleep(0.3)
    raise RuntimeError('The packaged member process did not restart')


def restart_member(member, *, abrupt=False):
    if abrupt:
        arm_member_crash(member)
        os.kill(int(member.pid), signal.SIGKILL)
    else:
        (DESKTOP / 'restart-member').touch()
        member.activate()
        member.key('Alt+F4')
    return wait_member_restart(member, abrupt=abrupt)


def submit_attachment(window, fixture, marker):
    choose_file(window, fixture.name)
    window.click_at(550, window.geometry(window.main)[1] - 62)
    window.enter(marker)
    window.key('Return')
    window.locate('Uploading attachments')


def crash_transfer_probes(windows, password):
    owner, member, peer = windows
    source = FIXTURES / 'crash-transfer.txt'
    source.write_bytes(b'Synthetic native crash transfer\n' * 70000)
    vault_route, upload_route = 'vault-transfer', 'crash-upload'
    marker = 'Native crash transfer fixture'
    create_channel(owner, vault_route, True)
    create_channel(owner, upload_route, True)
    select_channel(owner, vault_route, administrator=True)
    submit_attachment(owner, source, marker)
    owner.locate('Accepted by server', timeout=80)
    failed = False

    def observe_failure(procedure, error):
        record(procedure, 'fail', str(error) if isinstance(error, RuntimeError) else type(error).__name__)

    def start_download(destination):
        select_channel(member, vault_route)
        member.locate(marker)
        prepare_save_dialog(member, source.name, destination)
        member.click('Save')
        member.locate('Downloading attachment')

    def prove_no_publication(destination):
        if destination.exists() or list(DESTINATIONS.glob('.cords-download-*')):
            raise RuntimeError('Interrupted download left a destination or named publication file')

    procedure = 'CORDS-NATIVE-ATTACHMENT-014'
    try:
        select_channel(member, upload_route)
        submit_attachment(member, source, 'Upload interrupted before relay acceptance')
        (EVIDENCE / 'before-upload-sigkill.png').write_bytes(member.capture())
        member = restart_member(member, abrupt=True)
        unlock_identity(member, 'Alpha', password)
        select_channel(peer, upload_route)
        peer.locate('No messages yet')
        select_channel(member, upload_route)
        # Depending on its durable handoff, the interrupted composer may
        # still display the file. Reuse that file or explicitly select it again.
        try:
            member.locate(source.name, '730x240+325+500', timeout=4)
        except RuntimeError:
            choose_file(member, source.name)
        member.click_at(550, member.geometry(member.main)[1] - 62)
        member.key('ctrl+a')
        member.enter('Explicit upload after native process exit')
        member.key('Return')
        select_channel(peer, upload_route)
        peer.locate('Explicit upload after native process exit', timeout=90)
        saved = DESTINATIONS / 'abrupt-upload-recipient.txt'
        save_file(peer, source.name, saved, timeout=80)
        record_digest(upload_route, 2, source, saved)
        record(procedure, 'pass', 'SIGKILL during upload left peer history empty; the explicitly submitted retry was received and its file verified')
    except (RuntimeError, OSError, subprocess.SubprocessError) as error:
        failed = True
        observe_failure(procedure, error)

    procedure = 'CORDS-NATIVE-ATTACHMENT-015'
    try:
        saved = DESTINATIONS / 'abrupt-download.txt'
        start_download(saved)
        (EVIDENCE / 'before-download-sigkill.png').write_bytes(member.capture())
        member = restart_member(member, abrupt=True)
        member.locate('Which account are you using?')
        prove_no_publication(saved)
        unlock_identity(member, 'Alpha', password)
        select_channel(member, vault_route)
        prove_no_publication(saved)
        save_file(member, source.name, saved, timeout=80)
        record_digest(vault_route, 1, source, saved)
        record(procedure, 'pass', 'SIGKILL during download left no final or named staging file; explicit retry after unlock verified the source bytes')
    except (RuntimeError, OSError, subprocess.SubprocessError) as error:
        failed = True
        observe_failure(procedure, error)

    procedure = 'CORDS-NATIVE-ATTACHMENT-016'
    try:
        member.activate()
        member.key('ctrl+l')
        alternate = create_identity(member, 'Alternate')
        member.key('ctrl+l')
        unlock_identity(member, 'Alpha', password)
        saved = DESTINATIONS / 'vault-switch-download.txt'
        start_download(saved)
        member.key('ctrl+l')
        unlock_identity(member, 'Alternate', alternate)
        member.locate('Choose a conversation')
        prove_no_publication(saved)
        (EVIDENCE / 'alternate-vault-after-switch.png').write_bytes(member.capture())
        member.key('ctrl+l')
        unlock_identity(member, 'Alpha', password)
        select_channel(member, vault_route)
        prove_no_publication(saved)
        save_file(member, source.name, saved, timeout=80)
        record_digest(vault_route, 1, source, saved)
        record(procedure, 'pass', 'Switched into a distinct local vault during download and verified cancellation and the original vault’s explicit retry')
    except (RuntimeError, OSError, subprocess.SubprocessError) as error:
        failed = True
        observe_failure(procedure, error)
    return int(failed)


def transfer_lifecycle_probe(windows, second_fixture, password):
    owner, member, _ = windows
    source = FIXTURES / 'active-transfer.txt'
    source.write_bytes(b'Synthetic active transfer fixture\n' * 70000)
    route, control = 'transfer-source', 'transfer-control'
    marker = 'Transfer lifecycle source attachment'
    create_channel(owner, route, True)
    create_channel(owner, control, True)
    select_channel(owner, route, administrator=True)
    choose_file(owner, source.name)
    owner.click_at(550, owner.geometry(owner.main)[1] - 62)
    owner.enter(marker)
    owner.key('Return')
    failed = False
    try:
        owner.locate('Uploading attachments')
        select_channel(owner, control, administrator=True)
        choose_file(owner, second_fixture.name)
        owner.locate('Uploading attachments', timeout=4)
        (EVIDENCE / 'staged-during-active-upload.png').write_bytes(owner.capture())
        select_channel(owner, route, administrator=True)
        owner.locate(marker, timeout=60)
        select_channel(owner, control, administrator=True)
        owner.locate(second_fixture.name, '730x240+325+500')
        record('CORDS-NATIVE-ATTACHMENT-011', 'pass', 'Staged a second route while the source upload was active and preserved its draft after completion')
    except (RuntimeError, OSError, subprocess.SubprocessError) as error:
        failed = True
        record('CORDS-NATIVE-ATTACHMENT-011', 'fail', str(error) if isinstance(error, RuntimeError) else type(error).__name__)
        (EVIDENCE / 'staged-during-active-upload-diagnostic.png').write_bytes(owner.capture())
        owner.key('Escape')

    for case, boundary in ((12, 'lock'), (13, 'close')):
        procedure = f'CORDS-NATIVE-ATTACHMENT-{case:03d}'
        destination = DESTINATIONS / f'active-transfer-{boundary}.txt'
        try:
            select_channel(member, route)
            member.locate(marker, timeout=60)
            prepare_save_dialog(member, source.name, destination)
            member.click('Save')
            member.locate('Downloading attachment')
            if boundary == 'lock':
                member.key('ctrl+l')
            else:
                member = restart_member(member)
            member.locate('Which account are you using?')
            if destination.exists():
                raise RuntimeError(f'Active download published through account {boundary}')
            unlock_identity(member, 'Alpha', password)
            select_channel(member, route)
            if destination.exists():
                raise RuntimeError(f'Interrupted download resumed implicitly after {boundary}')
            save_file(member, source.name, destination)
            record_digest(route, 1, source, destination)
            record(procedure, 'pass', f'Active download left no target through {boundary}; an explicit retry matched the source')
        except (RuntimeError, OSError, subprocess.SubprocessError) as error:
            failed = True
            record(procedure, 'fail', str(error) if isinstance(error, RuntimeError) else type(error).__name__)
    return int(failed)


def native_outgoing_rejection(windows, password):
    owner, member, _ = windows
    channel = 'outgoingcontrol'
    marker = 'Rejected outgoing marker'
    create_channel(owner, channel, True)
    select_channel(owner, channel, administrator=True)
    owner.click_at(180, 68)
    owner.click('Server settings')
    owner.click('Channels', '205x535+0+96')
    owner.click('Load channel permissions')
    owner.locate('Channel role overrides')
    owner.click('$admin', '740x65+244+260')
    owner.click('$default')
    _, send_row = owner.locate('Send messages', '170x345+235+225')
    owner.click_at(420, send_row)
    owner.key('End')
    owner.key('Return')
    owner.click_at(352, send_row + 41)
    time.sleep(2)

    select_channel(member, channel)
    member.click_at(550, member.geometry(member.main)[1] - 62)
    member.enter(marker)
    member.key('Return')
    member.locate(marker)
    member.locate('Send failed', timeout=30)
    member.locate('Message #outgoingcontrol', '555x68+445+665')
    (EVIDENCE / 'outgoing-rejected.png').write_bytes(member.capture())

    owner.activate()
    owner.click('Restore inheritance')
    owner.key('Escape')
    select_channel(member, channel)
    member.click_at(550, member.geometry(member.main)[1] - 62)
    member.enter('Ordinary send after permission restoration')
    member.key('Return')
    select_channel(owner, channel, administrator=True)
    owner.locate('Ordinary send after permission restoration', timeout=35)

    restarted = restart_member(member)
    unlock_identity(restarted, 'Alpha', password)
    restarted.locate(marker, timeout=50)
    restarted.locate('Send failed')
    (EVIDENCE / 'outgoing-rejected-after-restart.png').write_bytes(restarted.capture())


def main():
    execute('systemd-detect-virt', '--quiet', '--vm')
    if not (DESKTOP / 'control.env').stat().st_uid == os.getuid():
        raise RuntimeError('Private display metadata is not owned by the test user')
    start = sys.argv[1:]
    resume_admission = start == ['--resume-admission']
    resume_approval = start == ['--resume-approval']
    use_existing_channels = start in (['--existing-channels'], ['--receive-existing-mls'], ['--receive-existing'])
    received_existing_mls = start == ['--receive-existing-mls']
    receive_only = start == ['--receive-existing']
    publication_only = start == ['--publication-only']
    use_existing_public = start == ['--existing-public']
    transfers_only = start == ['--transfers-only'] or use_existing_channels or use_existing_public or publication_only
    EVIDENCE.mkdir(mode=0o700, exist_ok=resume_admission or resume_approval or transfers_only)
    DESTINATIONS.mkdir(mode=0o700, exist_ok=True)
    FIXTURES.mkdir(mode=0o700, exist_ok=True)
    connection = json.loads(sys.stdin.readline())
    env = execute('bash', '-c', 'set -a; source "$HOME/cords-desktop/control.env"; env -0')
    values = dict(pair.split('=', 1) for pair in env.decode().split('\0') if '=' in pair)
    for name in ('DISPLAY', 'XAUTHORITY'):
        os.environ[name] = values[name]
    windows = [Window(values[name]) for name in ('OWNER_PID', 'MEMBER_PID', 'BRAVO_PID')]
    owner, *members = windows
    passwords = {}
    procedure = 'CORDS-NATIVE-ATTACHMENT-001'
    try:
        owner.activate()
        if not resume_approval and not transfers_only:
            if resume_admission:
                owner.key('Escape')
            else:
                owner.locate('Which account are you using?')
                (EVIDENCE / 'account-picker.png').write_bytes(owner.capture())
                for window, name in zip(windows, ('Owner', 'Alpha', 'Bravo'), strict=True):
                    passwords[name] = create_identity(window, name)
            connect(owner, connection['origin'])
            owner.locate('Claim this server')
            owner.click('One-time server claim code')
            owner.enter(connection.pop('claim'), confidential=True)
            owner.key('Tab')
            owner.key('space')
            owner.locate('Text channels')
            for member in members:
                connect(member, connection['origin'])
                member.locate('Waiting for administrator approval')
            owner.activate()
            owner.click_at(180, 68)
            owner.click('Server settings')
            owner.click('Requests', '205x535+0+96')
        if not transfers_only:
            owner.locate('Membership requests')
            for label in ('2 requests loaded', '1 request loaded'):
                _, heading = owner.locate(label)
                owner.click_at(296, heading + 90)
            owner.click('Close', '215x70+860+30')
            for member in members:
                member.activate()
                member.locate('Choose a conversation', timeout=55)
            record(procedure, 'pass', 'Three independent vaults created and admitted through the packaged GUI')
            owner.activate()
            (EVIDENCE / 'owner-after-admission.png').write_bytes(owner.capture())
    except (RuntimeError, OSError, subprocess.SubprocessError) as error:
        record(procedure, 'fail', str(error) if isinstance(error, RuntimeError) else type(error).__name__)
        for inapplicable in ('CORDS-NATIVE-ATTACHMENT-002', 'CORDS-NATIVE-ATTACHMENT-003'):
            record(inapplicable, 'unavailable', 'Three-account native setup did not complete')
        return 1

    sources = [FIXTURES / name for name in ('fixture-cobalt.txt', 'fixture-amber.txt', 'fixture-removed.txt')]
    for source in sources:
        source.write_bytes((f'Cords synthetic marker {source.name}\n'.encode()) * 15000)
    if connection.get('transfer_lifecycle'):
        return transfer_lifecycle_probe(windows, sources[1], passwords['Alpha'])
    if connection.get('crash_transfers'):
        return crash_transfer_probes(windows, passwords['Alpha'])
    if connection.get('native_recovery'):
        from native_attachment_recovery import exercise
        return exercise(sys.modules[__name__], windows, sources[0], passwords['Alpha'])
    if connection.get('transfer_revocation'):
        from native_attachment_revocation import exercise
        return exercise(sys.modules[__name__], windows)
    if connection.get('publication_crashes'):
        from native_publication_crashes import exercise
        return exercise(sys.modules[__name__], windows, sources[0], passwords['Alpha'])
    if connection.get('save_edges'):
        failed = filesystem_edge_cases(windows, sources[0])
        procedure = 'CORDS-NATIVE-OUTGOING-005'
        try:
            native_outgoing_rejection(windows, passwords['Alpha'])
            record(procedure, 'pass', 'Verified rejected send, cleared composer, restoration, and failed row after packaged restart')
        except (RuntimeError, OSError, subprocess.SubprocessError) as error:
            failed = True
            record(procedure, 'fail', str(error) if isinstance(error, RuntimeError) else type(error).__name__)
        return int(failed)
    failed = False
    routes = (
        ('CORDS-NATIVE-ATTACHMENT-002', 'public-files', True, sources[:2], sources[2]),
        ('CORDS-NATIVE-ATTACHMENT-003', 'secret-files', False, sources[:1], None),
    )
    for procedure, channel, public, files, removed in (() if publication_only else routes):
        try:
            if not use_existing_channels and not (public and use_existing_public):
                create_channel(owner, channel, public)
                if not public:
                    enroll_mls_devices(windows, channel)
            exercise_route(windows, channel, files, removed,
                           submit=not receive_only and (public or not received_existing_mls))
            record(procedure, 'pass', 'Both member vaults downloaded the submitted files with matching SHA-256')
        except (RuntimeError, OSError, subprocess.SubprocessError) as error:
            failed = True
            record(procedure, 'fail', str(error) if isinstance(error, RuntimeError) else type(error).__name__)
            # Account setup has completed and the scenario is using only
            # synthetic chat and local filenames from this point on.
            for number, window in enumerate(windows):
                window.activate()
                (EVIDENCE / f'{channel}-diagnostic-{number}.png').write_bytes(window.capture())
                window.key('Escape')
    if connection.get('attachment_delay'):
        procedure = 'CORDS-NATIVE-ATTACHMENT-004'
        try:
            scheduling_probe(windows, sources[2])
            record(procedure, 'pass', 'Cancelled and retried an upload, navigated while progress was visible, and verified unrelated text at a peer')
        except (RuntimeError, OSError, subprocess.SubprocessError) as error:
            failed = True
            record(procedure, 'fail', str(error) if isinstance(error, RuntimeError) else type(error).__name__)
    procedure = 'CORDS-NATIVE-ATTACHMENT-005'
    try:
        publication_probe(members[0], sources[0], resume=publication_only)
        record(procedure, 'pass', 'Verified Unicode and space basename, cancelled dialog, and denied unwritable destination')
    except (RuntimeError, OSError, subprocess.SubprocessError) as error:
        failed = True
        record(procedure, 'fail', str(error) if isinstance(error, RuntimeError) else type(error).__name__)
    if connection.get('attachment_delay'):
        procedure = 'CORDS-NATIVE-ATTACHMENT-006'
        try:
            download_cancel_probe(members[0], sources[0])
            record(procedure, 'pass', 'Cancelled an active download without publishing it and verified bytes after retry')
        except (RuntimeError, OSError, subprocess.SubprocessError) as error:
            failed = True
            record(procedure, 'fail', str(error) if isinstance(error, RuntimeError) else type(error).__name__)
    return int(failed)


if __name__ == '__main__':
    os.umask(0o077)
    raise SystemExit(main())
