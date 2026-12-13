"""Use Linux syscall catchpoints around the unchanged packaged Save operation."""

import json
import queue
import stat
import subprocess
import threading


def trigger(ui, member, source, destination, boundary):
    ui.prepare_save_dialog(member, source.name, destination)
    button = member.locate('Save')
    ui.arm_member_crash(member)
    script = ui.HOME / 'native_publication_breakpoint.py'
    args = ['sudo', '-n', 'env', f'CORDS_PUBLICATION_BOUNDARY={boundary}',
            f'CORDS_PUBLICATION_DESTINATION={destination}', 'gdb', '--nx', '--batch',
            '-iex', 'set auto-load off', '-iex', 'set debuginfod enabled off',
            '-p', member.pid, '-ex', f'source {script}']
    with subprocess.Popen(args, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors='replace') as debugger:
        markers = queue.Queue()

        def read_markers():
            for line in debugger.stdout:
                if line.startswith('CORDS_GDB_'):
                    markers.put(line.strip())
            markers.put(None)

        collector = threading.Thread(target=read_markers, daemon=True)
        collector.start()
        try:
            if markers.get(timeout=25) != 'CORDS_GDB_READY':
                raise RuntimeError('Debugger could not arm the requested save boundary')
            member.click_at(*button)
            observed = markers.get(timeout=90)
            if not observed or not observed.startswith(f'CORDS_GDB_BOUNDARY {boundary} '):
                raise RuntimeError('Debugger did not observe the requested save boundary')
            debugger.wait(timeout=15)
            return observed
        except queue.Empty as error:
            raise RuntimeError('Debugger timed out before the requested save boundary') from error
        finally:
            if debugger.poll() is None:
                ui.execute('sudo', '-n', 'kill', '-TERM', debugger.pid)
                debugger.wait(timeout=15)
            if (ui.DESKTOP / 'restart-member').exists() and (ui.Path(f'/proc/{member.pid}')).exists():
                (ui.DESKTOP / 'restart-member').unlink(missing_ok=True)


def temporary_files(directory):
    return sorted(directory.glob('.cords-download-*'))


def typed_absolute_path(ui, member, source, channel):
    intended = ui.DESTINATIONS / 'typed-absolute-target.txt'
    folder = ui.DESTINATIONS / 'Path input'
    prefixed = folder / str(intended).lstrip('/')
    prefixed.parent.mkdir(mode=0o700, parents=True)
    ui.prepare_save_dialog(member, source.name, folder / intended.name, filename=str(intended))
    (ui.EVIDENCE / 'typed-absolute-input.png').write_bytes(member.capture())
    member.click('Save')
    try:
        member.locate('Attachment saved', timeout=25)
    except RuntimeError:
        if prefixed.exists() or intended.exists():
            raise RuntimeError('A destination was published without the expected GUI confirmation')
        member.locate('Cannot open private staging in the selected folder', timeout=5)
        return 'The fallback rejected the typed absolute filename without publication'
    if prefixed.exists():
        ui.record_digest(channel, 1, source, prefixed)
        raise RuntimeError('The fallback prefixed the typed absolute filename with the current folder and published at that unintended path')
    ui.record_digest(channel, 1, source, intended)
    return 'The fallback published only at the exact typed absolute path and the result matched the source'


def exercise(ui, windows, source, password):
    owner, member, _ = windows
    channel = 'native-publication-crashes'
    ui.create_channel(owner, channel, True)
    ui.select_channel(owner, channel, administrator=True)
    ui.submit_attachment(owner, source, 'Verified publication crash fixture')
    owner.locate('Accepted by server', timeout=80)
    failed = False
    for case, boundary in enumerate(('create', 'copy', 'before', 'after'), 24):
        procedure = f'CORDS-NATIVE-ATTACHMENT-{case:03d}'
        directory = ui.DESTINATIONS / f'Crash {boundary}'
        directory.mkdir(mode=0o700)
        destination = directory / 'result.txt'
        try:
            ui.select_channel(member, channel)
            observed = trigger(ui, member, source, destination, boundary)
            member = ui.wait_member_restart(member, abrupt=True)
            ui.unlock_identity(member, 'Alpha', password)
            ui.select_channel(member, channel)
            temporaries = temporary_files(directory)
            with (ui.EVIDENCE / 'native-publication-boundaries.jsonl').open('a', encoding='utf-8') as evidence:
                evidence.write(json.dumps(dict(procedure=procedure, observed=observed, destination_present=destination.exists(),
                                               abandoned=[dict(bytes=path.stat().st_size, mode=oct(stat.S_IMODE(path.stat().st_mode)))
                                                          for path in temporaries])) + '\n')
            if boundary == 'after':
                ui.record_digest(channel, 1, source, destination)
            elif destination.exists():
                raise RuntimeError('Interrupted publication exposed a destination before the no-clobber syscall completed')
            if temporaries:
                failed = True
                ui.record(procedure, 'fail', 'The destination boundary held; the packaged restart left a named staging file in the synthetic folder')
                continue
            if boundary != 'after':
                ui.save_file(member, source.name, destination, timeout=80)
                ui.record_digest(channel, 1, source, destination)
            ui.record(procedure, 'pass', 'Observed the syscall boundary, verified the filesystem after SIGKILL, and verified the saved bytes')
        except (RuntimeError, OSError, subprocess.SubprocessError) as error:
            failed = True
            ui.record(procedure, 'fail', str(error) if isinstance(error, RuntimeError) else type(error).__name__)
    procedure = 'CORDS-NATIVE-ATTACHMENT-028'
    try:
        ui.select_channel(member, channel)
        ui.record(procedure, 'pass', typed_absolute_path(ui, member, source, channel))
    except (RuntimeError, OSError, subprocess.SubprocessError) as error:
        failed = True
        ui.record(procedure, 'fail', str(error) if isinstance(error, RuntimeError) else type(error).__name__)
        (ui.EVIDENCE / 'typed-absolute-result.png').write_bytes(member.capture())
    return int(failed)
