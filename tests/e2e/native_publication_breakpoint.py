"""GDB command file for exact Linux x86-64 save boundaries in the synthetic guest."""

import os
from pathlib import Path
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
             'before': 'linkat renameat2', 'after': 'linkat renameat2'}
    syscall_names = {1: 'write', 18: 'pwrite64', 20: 'writev', 40: 'sendfile',
                     257: 'openat', 265: 'linkat', 316: 'renameat2', 326: 'copy_file_range'}
    gdb.execute('catch syscall ' + calls[boundary], to_string=True)
    print('CORDS_GDB_READY', flush=True)
    while True:
        gdb.execute('continue', to_string=True)
        if not gdb.selected_inferior().pid:
            raise RuntimeError('Packaged process exited before the requested syscall boundary')
        try:
            call = syscall_names.get(register('orig_rax'))
            if call not in calls[boundary].split():
                continue
            # Linux x86-64 reports -ENOSYS in RAX at ptrace syscall entry.
            entering = register('rax') == -38
            if boundary == 'create':
                flags = register('rdx')
                relevant = entering and flags & os.O_TMPFILE == os.O_TMPFILE and pathname('rsi') == str(destination.parent)
            elif boundary == 'copy':
                descriptor = register('rdx' if call == 'copy_file_range' else 'rdi')
                target = Path(os.readlink(f'/proc/{pid}/fd/{descriptor}'))
                relevant = entering and target.parent == destination.parent and target.name.startswith(('#', '.cords-download-'))
            else:
                expected_flags = 0x400 if call == 'linkat' else 1
                relevant = (entering == (boundary == 'before') and pathname('r10') == str(destination)
                            and register('r8') == expected_flags
                            and (boundary == 'before' or register('rax') == 0))
        except (OSError, gdb.error, UnicodeError):
            continue
        if relevant:
            print(f'CORDS_GDB_BOUNDARY {boundary} {call} {pid}', flush=True)
            os.kill(pid, signal.SIGKILL)
            gdb.execute('continue', to_string=True)
            return


stop_at_publication()
