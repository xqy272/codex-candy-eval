"""Exercise the quota pool and real CPR routing with the loopback quota fixture."""

import base64
from datetime import datetime, timezone
import json
import sys
import time
import urllib.request

from native_client import Client, ROOT, WORK


client = Client()
assert client.control.get('pool_quota_fixture') is True, 'Start run_host.py with --pool-quota-fixture'
state_path = WORK / 'state.json'
report_path = WORK / 'account-pool-native.json'
fixture_path = WORK / 'pool-fixture.json'
ledger_path = WORK / 'upstream-observations.json'
old = json.loads(state_path.read_text())


def read(path):
    return json.loads(path.read_text())


def write(path, value):
    temporary = path.with_suffix('.tmp')
    temporary.write_text(json.dumps(value, indent=2), encoding='utf-8')
    temporary.replace(path)


def route(path, data=None):
    status, value = client.route(path, data)
    assert status == 200, (path, status, value)
    return value


def until(check, timeout=60):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if (result := check()) is not None and result is not False:
            return result
        time.sleep(.4)
    raise AssertionError(f'Timed out waiting for {check.__name__}')


def checkpoint(description):
    report['checks'].append(description)
    write(report_path, report)
    print('PASS ' + description, flush=True)


def overview(key_id=None, history=True):
    return route('api/pool/overview', {'clientKeyId': key_id, 'history': history})


def credential(alias, plan):
    def b64(value):
        return base64.urlsafe_b64encode(json.dumps(value).encode()).decode().rstrip('=')
    claims = {'exp': int(time.time()) + 5 * 86400, 'email': f'pool-{alias.lower()}@example.invalid',
              'https://api.openai.com/auth': {'chatgpt_plan_type': plan,
              'chatgpt_account_id': f'isolated-pool-{alias}', 'chatgpt_user_id': f'isolated-user-{alias}'}}
    return '.'.join([b64({'alg': 'RS256'}), b64(claims), f'unverified-fixture-pool-{alias.lower()}'])


def complete_with_key(key):
    # No forced account or session identifier. The host chooses among this key's group members.
    request = urllib.request.Request(client.base + '/v1/responses',
        headers={'Authorization': 'Bearer ' + key, 'Content-Type': 'application/json'},
        data=json.dumps({'model': 'eval-pool', 'input': 'pool fixture', 'stream': False, 'store': False}).encode())
    with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(request, timeout=25) as response:
        assert json.load(response)['status'] == 'completed'


def assert_unchanged(report_before):
    assert all(route(path) == value for path, value in report_before.items())


if sys.argv[1:] == ['upgrade']:
    archive = ROOT / 'dist/cloudops.codex-candy-eval-1.4.7-x86_64-unknown-linux-gnu.tar.gz'
    installed_snapshot = {path: route(path) for path in ('api/history', 'api/workspace', 'api/batches', 'api/tasks')}
    _, digest = client.install(archive)
    instance = next(item for item in client.api('/api/admin/plugins/instances') if item['id'] == old['instanceId'])
    client.api('/api/admin/plugins/instances/switch-version', {'id': instance['id'],
        'target': {'artifactSha256': digest, 'expectedRevision': instance['revision']}})
    until(lambda: client.extension()['target']['artifactSha256'] == digest)
    assert_unchanged(installed_snapshot)
    report = {'archiveSha256': digest, 'checkedAtUtc': datetime.now(timezone.utc).isoformat(), 'checks': []}
    old['poolArchiveSha256'] = digest
    write(state_path, old)
    checkpoint('Published 1.4.6 state survived the same-instance upgrade on CPR 3.53.1')

elif sys.argv[1:] in (['business'], ['baseline']):
    report = read(report_path) if sys.argv[1] == 'business' else {'archiveSha256': old['baselineSha256'], 'checks': []}
    assert client.extension()['target']['artifactSha256'] == report['archiveSha256']
    now = int(time.time())
    fixture = {alias: {'plan': plan, 'weekly': weekly, 'weeklyReset': now + hours * 3600,
        'short': 20, 'shortReset': now + 3 * 3600}
        for alias, plan, weekly, hours in [('F', 'plus', 90, 6), ('G', 'plus', 65, 48), ('H', 'pro', 10, 96)]}
    write(fixture_path, fixture)
    for alias, quota in fixture.items():
        client.api('/api/admin/accounts/import', {'provider': 'openai', 'data': {
            'name': f'Pool {alias}', 'accessToken': credential(alias, quota['plan']),
        }})
    accounts = {row['email'].split('@')[0][-1].upper(): row['account_id'] for row in route('api/snapshot')['accounts']
                if (row['email'] or '').startswith('pool-')}
    assert set(accounts) == set(fixture)
    source_group = client.api('/api/admin/account-groups/create', {'name': 'Pool source fixture', 'color': '#314DBFFF'})['id']
    client.api('/api/admin/accounts/batch-update', {'accountIds': list(accounts.values()), 'groupIds': [source_group]})
    source = client.api('/api/admin/client-keys/create', {'name': 'Pool source fixture', 'groupIds': [source_group],
        'maxConcurrency': 1, 'requestsPerMinute': 0})['id']
    ids = accounts.values()

    def quota_rows():
        current = overview(source, history=False)
        return current if len(current['accounts']) == 3 and all(row['quota']['weekly'] for row in current['accounts']) else None

    projected = until(quota_rows)
    by_id = {row['id']: row['quota'] for row in projected['accounts']}
    assert {key: by_id[value]['weekly']['used'] for key, value in accounts.items()} == {key: q['weekly'] for key, q in fixture.items()}
    assert [by_id[accounts[key]]['weekly']['resetAtMs'] for key in 'FGH'] == [fixture[key]['weeklyReset'] * 1000 for key in 'FGH']
    assert projected['rotation']['record']['settings'] is None
    assert projected['warmup'] is not None
    checkpoint('Native quota bridge kept independent 7-day resets, 5-hour limits and source scope; rotation started off')

    def catalog_ready():
        status, value = client.route('api/models', {'clientKeyId': source})
        if status == 502:
            return False
        assert status == 200
        return 'eval-pool' in value['models']

    until(catalog_ready)
    for alias, account in accounts.items():
        seed = {'id': 'pool-history-' + alias.lower(), 'accountId': account, 'clientKeyId': source,
                'model': 'eval-pool', 'effort': '', 'kind': 'candy'}
        result = route('api/run', seed)
        assert result['record']['status'] == 'correct', result['record']['status']

    def with_plans():
        value = overview(source)
        plans = {row['id']: row['history']['plan'] for row in value['accounts']}
        return value if all(plans.get(accounts[alias]) == fixture[alias]['plan'] for alias in fixture) else None

    # An explicit quota observation changes the cache key after the completed model fixtures.
    refreshed = route('api/pool/refresh', {'clientKeyId': source, 'accountIds': list(ids)})
    assert set(refreshed['results'].values()) == {'updated'}, refreshed
    until(with_plans)
    checkpoint('Same-bucket Provider history distinguished Plus and Pro after controlled completed requests')

    settings = {'enabled': True, 'sourceAccountIds': list(ids), 'strategy': 'resetFirst', 'activeCount': 1, 'minimumRemaining': 5}
    configured = route('api/pool/rotation', {'expectedRevision': 0, 'settings': settings})['record']
    assert configured['outcome'] == 'applied' and configured['members'] == [accounts['F']], configured
    assert client.route('api/pool/rotation', {'expectedRevision': 0, 'settings': settings})[0] == 409
    rotation_group = configured['group']['id']
    assert rotation_group != source_group
    key = client.api('/api/admin/client-keys/create', {'name': 'Isolated rotation exercise', 'groupIds': [rotation_group],
        'maxConcurrency': 1, 'requestsPerMinute': 0})['plaintextKey']
    complete_with_key(key)
    before = until(lambda: (data if data['timeline'][-1]['account'] == 'F' and len(data['timeline']) >= 5 else None)
                   if (data := read(ledger_path))['timeline'] else None)
    checkpoint('Opt-in setup created a dedicated group, rejected a stale setting write and routed the bound Key to the earliest reset')

    fixture['F']['weekly'] = 98
    fixture['H']['fail'] = True
    write(fixture_path, fixture)
    result = route('api/pool/refresh', {'clientKeyId': source, 'accountIds': [accounts['F'], accounts['H']]})
    assert result['results'] == {accounts['F']: 'updated', accounts['H']: 'failed'}, result
    after = overview(source)
    assert next(row for row in after['accounts'] if row['id'] == accounts['F'])['quota']['weekly']['used'] == 98
    assert next(row for row in after['accounts'] if row['id'] == accounts['H'])['quota']['weekly']['used'] == 10
    assert client.route('api/pool/refresh', {'clientKeyId': source, 'accountIds': [old['accounts'][0]['account_id']]})[0] == 409
    checkpoint('Explicit batch refresh preserved the good observation on a failed account and rejected an account outside the pool')

    def rotated():
        value = overview(source)['rotation']['record']
        return value if value['members'] == [accounts['G']] and value['outcome'] == 'applied' else None

    changed = until(rotated, 120)
    if client.control.get('cache_fixture'):
        # Same cycle as the first model fixture. Only the second G completion pays this delta.
        fixture['G'].update(weekly=75, short=40)
        write(fixture_path, fixture)
    complete_with_key(key)
    until(lambda: (data if len(data['timeline']) > len(before['timeline']) and data['timeline'][-1]['account'] == 'G' else None)
          if (data := read(ledger_path))['timeline'] else None)
    assert set(row['id'] for row in overview(source)['accounts']) == set(ids)
    checkpoint('Host maintenance rotated from the low weekly balance to the next backup; the bound Key followed and the source group kept all members')

    stopped = route('api/pool/rotation', {'expectedRevision': changed['revision'], 'settings': {**settings, 'enabled': False}})['record']
    assert not stopped['settings']['enabled'] and stopped['members'] == [accounts['G']]
    fixture['H'].pop('fail')
    write(fixture_path, fixture)
    old['poolSourceId'] = source
    old['poolAccounts'] = accounts
    old['poolRotationId'] = rotation_group
    write(state_path, old)
    checkpoint('Pausing automatic rotation preserved the existing scoped Key and group membership')

elif sys.argv[1:] == ['later-host']:
    report = read(report_path)
    assert client.extension()['target']['artifactSha256'] == report['archiveSha256']
    value = overview(old['poolSourceId'])
    assert len(value['accounts']) == 3
    assert value['warmup'] == {'enabled': False, 'cron': '', 'model': None}
    assert value['rotation']['record']['group']['id'] == old['poolRotationId']
    assert value['rotation']['record']['members'] == [old['poolAccounts']['G']]
    assert value['rotation']['record']['settings']['enabled'] is False
    assert route('api/history')['records']
    checkpoint('CPR 3.54.5 kept the source pool, paused rotation and old records, and supplied the global warmup settings')

else:
    raise SystemExit('Usage: account-pool.py upgrade|business|later-host')
