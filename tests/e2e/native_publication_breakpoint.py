"""GDB command file for exact Linux x86-64 save boundaries in the synthetic guest."""

import os
from pathlib import Path
import re
import signal

import gdb


def register(name):
    return int(gdb.parse_and_eval(f'(long)${name}'))


def pathname(name):
    pointer = gdb.parse_and_eval(f'(const char *)${name}')
    return pointer.string(encoding='utf-8', errors='replace')


def stop_at_publication():
    boundary = os.environ['CORDS_PUBLICATION_BOUNDARY']
    destination = Path(os.environ['CORDS_PUBLICATION_DESTINATION'])
    pid = gdb.selected_inferior().pid
    calls = {'create': 'openat', 'copy': 'write writev pwrite64 copy_file_range sendfile',
             'before': 'renameat2', 'after': 'renameat2'}
    gdb.execute('catch syscall ' + calls[boundary], to_string=True)
    print('CORDS_GDB_READY', flush=True)
    while True:
        stopped = gdb.execute('continue', to_string=True)
        match = re.search(r"(call to|returned from) syscall ['\"]?([a-z0-9_]+)['\"]?", stopped)
        if not match:
            if not gdb.selected_inferior().pid:
                raise RuntimeError('Packaged process exited before the requested syscall boundary')
            continue
        phase, call = match.groups()
        try:
            if boundary == 'create':
                flags = register('rdx')
                relevant = phase == 'call to' and flags & os.O_TMPFILE == os.O_TMPFILE and pathname('rsi') == str(destination.parent)
            elif boundary == 'copy':
                descriptor = register('rdx' if call == 'copy_file_range' else 'rdi')
                target = Path(os.readlink(f'/proc/{pid}/fd/{descriptor}'))
                relevant = phase == 'call to' and target.parent == destination.parent and target.name.startswith('.cords-download-')
            else:
                wanted = 'call to' if boundary == 'before' else 'returned from'
                relevant = (phase == wanted and pathname('r10') == str(destination) and register('r8') == 1
                            and (boundary == 'before' or register('rax') == 0))
        except (OSError, gdb.error, UnicodeError):
            continue
        if relevant:
            print(f'CORDS_GDB_BOUNDARY {boundary} {call} {pid}', flush=True)
            os.kill(pid, signal.SIGKILL)
            gdb.execute('continue', to_string=True)
            return


stop_at_publication()
