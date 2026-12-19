"""Seven-account public channel acceptance against a disposable Cords deployment."""

import json
import secrets
import uuid

from host import command
from scenarios import Client, UnexpectedOperationResult


CHANNEL_GRANTS = {
    'general': set(),
    'channel-a': {'administrator', 'user-a', 'user-ab'},
    'channel-b': {'administrator', 'user-b', 'user-ab'},
    'staff': {'administrator'},
}
CHANNEL_PERMISSIONS = ['channel.view', 'channel.read', 'channel.write']


def configure_override(scenarios, route, roles):
    """Seed the same policy representation used by existing server integration fixtures."""
    overrides = {'builtin:default': {'allow': [], 'deny': CHANNEL_PERMISSIONS}}
    overrides.update({role: {'allow': CHANNEL_PERMISSIONS, 'deny': []} for role in roles})
    query = "UPDATE channel_access_policy SET overrides=:'overrides'::jsonb WHERE channel_id=:'route';"
    result = command(['docker', 'exec', '-i', scenarios.deployment.name + '-postgres',
                      'psql', '-X', '-v', 'ON_ERROR_STOP=1', '-U', 'cords', '-d', 'cords',
                      '-v', 'route=' + route, '-v', 'overrides=' + json.dumps(overrides)],
                     input=query, capture_output=True)
    assert result.stdout.strip() == 'UPDATE 1', 'Expected exactly one owned channel policy row'


def role_matrix(scenarios):
    accounts = dict(zip(('owner', 'administrator', 'user-a'), scenarios.clients, strict=True))
    owner = accounts['owner']
    for index, label in enumerate(('user-b', 'user-ab', 'user-default', 'user-revoked')):
        client = Client(scenarios.vms[index % len(scenarios.vms)], scenarios.results.directory, label)
        scenarios.clients.append(client)
        accounts[label] = client
        assert client.op('trust', origin=scenarios.deployment.origin)['server_id'] == scenarios.pin
        assert client.op('request-admission')['admission_state'] == 'pending'
        owner.op('approve', device=client.initial['device_id'])
        client.op('authenticate')
    assert len({client.initial['account_id'] for client in accounts.values()}) == 7
    assert owner.op('role-catalog')['active'], 'Enforced RBAC is required for the matrix'

    def role_change(operation, **fields):
        revision = owner.op('role-catalog')['revision']
        return owner.op('change-role', request=dict(expected_revision=revision, request_id=secrets.token_hex(16),
                                                    change=dict(operation=operation, **fields)))

    role_a, role_b = (str(uuid.uuid4()) for _ in range(2))
    for role_id, name, priority in ((role_a, 'test-a', 10), (role_b, 'test-b', 11)):
        role_change('put_role', role=dict(id=role_id, name=name, color='#2277aa', description='Acceptance fixture',
                                         priority=priority, permissions=[], mentionable=False))
    for label, role_ids in {'administrator': ['builtin:admin'], 'user-a': [role_a],
                            'user-b': [role_b], 'user-ab': [role_a, role_b]}.items():
        for role_id in role_ids:
            role_change('assign_role', account_id=accounts[label].initial['account_id'], role_id=role_id)

    routes = {name: owner.op('create-with-mode', name=name, mode='public') for name in CHANNEL_GRANTS}
    for channel, roles in {'channel-a': ['builtin:admin', role_a], 'channel-b': ['builtin:admin', role_b],
                           'staff': ['builtin:admin']}.items():
        configure_override(scenarios, routes[channel], roles)

    revoked = accounts['user-revoked']
    revoked.op('revoke')
    revoked.close()
    revoked.start()
    revoked.op('authenticate', denied=True)
    scenarios.results.record('CORDS-FUNC-DEVICE-001', 'pass', 'Revoked device authentication rejected after restart')

    observations = scenarios.results.directory / 'role-matrix.jsonl'
    failures = []
    for label, client in accounts.items():
        listed = None if client is revoked else {channel['channel_id'] for channel in client.op('channels')}
        for name, route in routes.items():
            expected = label != 'user-revoked' and (name == 'general' or label == 'owner' or label in CHANNEL_GRANTS[name])
            row = dict(user=label, channel=name, expected=expected, discovery=None, open=None, send=None, received=None)
            if listed is not None:
                row['discovery'] = route in listed
                marker = f'Functional acceptance from {label} to {name}'
                # An explicit route request exercises the production client even when absent from navigation.
                checks = [('open', lambda: client.op('join', route=route, denied=not expected)),
                          ('send', lambda: client.op('send', route=route, body=marker, denied=not expected))]
                for field, check in checks:
                    try:
                        check()
                        row[field] = expected
                    except UnexpectedOperationResult:
                        row[field] = not expected
                if expected and row['send']:
                    client.op('sync')
                    row['received'] = any(message['body'] == marker for message in client.op('history', route=route))
                if any(row[field] != expected for field in ('discovery', 'open', 'send')) or row['received'] is False:
                    failures.append(f'{label}/{name}')
            with observations.open('a', encoding='utf-8') as stream:
                stream.write(json.dumps(row) + '\n')
    scenarios.results.record('CORDS-FUNC-RBAC-001', 'fail' if failures else 'pass',
                             ', '.join(failures) if failures else 'Available sessions match their configured access')

    union = accounts['user-ab']
    account = union.initial['account_id']
    request = dict(expected_revision=owner.op('role-catalog')['revision'], request_id=secrets.token_hex(16),
                   change=dict(operation='assign_role', account_id=account, role_id='builtin:admin'))
    union.op('change-role', request=request, denied=True)
    assert owner.op('role-catalog')['revision'] == request['expected_revision'], 'Denied role change advanced the catalog'
    union.close()  # The role is removed while this client is offline.
    role_change('revoke_role', account_id=account, role_id=role_a)
    union.start()
    union.op('authenticate')
    listed = {channel['channel_id'] for channel in union.op('channels')}
    assert routes['channel-a'] not in listed and routes['channel-b'] in listed
    union.op('send', route=routes['channel-a'], body='Offline removal must deny this message', denied=True)
    role_change('assign_role', account_id=account, role_id=role_a)
    assert routes['channel-a'] in {channel['channel_id'] for channel in union.op('channels')}
    scenarios.deployment.lifecycle('restart')
    union.close()
    union.start()
    union.op('authenticate')
    listed = {channel['channel_id'] for channel in union.op('channels')}
    assert routes['channel-a'] in listed and routes['channel-b'] in listed and routes['staff'] not in listed
    scenarios.results.record('CORDS-FUNC-RBAC-002', 'pass',
                             'Denied self-escalation, offline role removal, regrant and restart persistence')
