"""Attachment reconciliation through independent client processes and a real server restart."""


def exercise(scenarios):
    sender, *recipients = scenarios.clients
    public = sender.op('create-with-mode', name='attachment-public', mode='public')
    for recipient in recipients:
        recipient.op('join', route=public)

    accepted = []
    for route, mode in ((public, 'public'), (scenarios.route, 'mls')):
        for boundary in ('outbox_persisted.application', 'response_received.application'):
            marker = f'attachment-{mode}-{boundary}'
            plaintext = f'synthetic fixture for {marker}'
            object_id = sender.op('attachment-stage', route=route, synthetic_text=plaintext)
            sender.close()
            sender.start(crash_at=boundary)
            assert sender.fault_injection
            assert object_id in sender.op('attachment-staged')
            sender.op('attachment-send', route=route, object=object_id, body=marker, crash_exit=73)
            sender.close()
            sender.start()
            sender.op('connect')
            sender.op('retry')
            sender.op('retry')
            assert object_id not in sender.op('attachment-staged')
            accepted.append((route, marker, plaintext, object_id))
            verify(scenarios.clients, accepted[-1])
            scenarios.results.record(f'attachment-crash-reconcile-{mode}-{boundary}', 'pass')

    scenarios.deployment.lifecycle('restart')
    for client in scenarios.clients:
        assert client.op('trust', origin=scenarios.deployment.origin)['server_id'] == scenarios.pin
        client.op('connect')
    for fixture in accepted:
        verify(scenarios.clients, fixture)
    scenarios.results.record('attachment-content-after-server-restart', 'pass')


def verify(clients, staging):
    route, marker, plaintext, object_id = staging
    for client in clients:
        client.op('sync')
        history = client.op('history', route=route)
        matches = [message for message in history if message['body'] == marker]
        assert len(matches) == 1, 'attachment message missing or duplicated'
        descriptors = matches[0]['attachments']
        assert [entry['object_id'] for entry in descriptors] == [object_id]
        assert all('attachment_key' not in entry for entry in descriptors)
        assert client.op('attachment-verify', route=route,
                         message=matches[0]['message_id'], synthetic_text=plaintext)
