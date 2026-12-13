#!/usr/bin/env python3
"""Run-scoped TLS 1.3 TCP proxy, including unmodified WebSocket byte streams."""
import argparse
import os
from pathlib import Path
import re
import socket
import socketserver
import ssl
import threading
import time


def serve(port, target, certificate, key, backend_ca):
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.minimum_version = ssl.TLSVersion.TLSv1_3
    context.load_cert_chain(certificate, key)
    backend_context = ssl.create_default_context(cafile=backend_ca)
    backend_context.minimum_version = ssl.TLSVersion.TLSv1_3
    # An explicit opt-in keeps ordinary acceptance proxies byte-transparent.
    # The control files contain a route ID and fault mode, never HTTP data.
    fault = Path(certificate).parent / 'event-fault'
    faults_enabled = os.environ.get('CORDS_E2E_EVENT_FAULT') == '1'
    attachment_audit = os.environ.get('CORDS_E2E_ATTACHMENT_AUDIT') == '1'
    attachment_delay = int(os.environ.get('CORDS_E2E_ATTACHMENT_DELAY_MS', '0'))
    if not 0 <= attachment_delay <= 2500:
        raise ValueError('Synthetic attachment delay must be between 0 and 2500 ms')

    def intercept(data):
        if not faults_enabled or not data.startswith(b'POST /api/v1/routes/'):
            return ''
        route = re.match(rb'POST /api/v1/routes/([a-zA-Z0-9_-]+)/events HTTP/1\.[01]\r\n', data)
        if not route:
            return ''
        try:
            mode, selected = fault.read_text().split()
        except (FileNotFoundError, ValueError):
            return ''
        if selected.encode() != route[1] or mode not in ('before', 'after'):
            return ''
        return mode

    class Handler(socketserver.BaseRequestHandler):
        def handle(self):
            try:
                client = context.wrap_socket(self.request, server_side=True)
            except ssl.SSLError as exc:
                print('TLS rejection:', exc, flush=True)
                return
            with client, socket.create_connection(('127.0.0.1', target), timeout=10) as transport, \
                    backend_context.wrap_socket(transport, server_hostname='localhost') as backend:
                backend.settimeout(None)
                withhold_response = threading.Event()
                attachment_operation = None

                def copy(source, destination, upstream=False):
                    nonlocal attachment_operation
                    try:
                        while data := source.recv(65536):
                            if upstream:
                                attachment = re.match(rb'(GET|PUT|POST) /api/v1/attachments(?:[/ ]|\?)', data)
                                if attachment_audit and attachment:
                                    chunk = re.match(rb'(GET|PUT) /api/v1/attachments/[0-9a-f-]+/\d+ ', data)
                                    attachment_operation = chunk[1].decode() if chunk else None
                                if attachment_delay and attachment:
                                    time.sleep(attachment_delay / 1000)
                                mode = intercept(data)
                                if mode == 'before':
                                    print('event fault: request not forwarded', flush=True)
                                    time.sleep(3)
                                    return
                                if mode == 'after':
                                    withhold_response.set()
                            elif withhold_response.is_set():
                                status = re.match(rb'HTTP/1\.[01] (\d{3}) ', data)
                                code = status[1].decode() if status else 'unknown'
                                print(f'event fault: response withheld, HTTP status {code}', flush=True)
                                time.sleep(3)
                                return
                            elif attachment_operation:
                                status = re.match(rb'HTTP/1\.[01] (\d{3}) ', data)
                                if status:
                                    print(f'attachment fixture: {attachment_operation} {status[1].decode()}', flush=True)
                                    attachment_operation = None
                            destination.sendall(data)
                    except (OSError, ssl.SSLError) as exc:
                        print('proxy stream closed:', type(exc).__name__, flush=True)
                    finally:
                        try:
                            destination.shutdown(socket.SHUT_RDWR)
                        except OSError:
                            pass  # Already closed by its peer.

                reader = threading.Thread(target=copy, args=(client, backend, True), daemon=True)
                reader.start()
                copy(backend, client)
                reader.join(timeout=5)

    class Server(socketserver.ThreadingTCPServer):
        allow_reuse_address = True
        daemon_threads = True

    with Server(('192.168.86.54', port), Handler) as server:
        server.serve_forever()


if __name__ == '__main__':
    p = argparse.ArgumentParser()
    p.add_argument('port', type=int)
    p.add_argument('target', type=int)
    p.add_argument('certificate')
    p.add_argument('key')
    p.add_argument('backend_ca')
    a = p.parse_args()
    serve(a.port, a.target, a.certificate, a.key, a.backend_ca)
