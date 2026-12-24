import { test, beforeEach, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import { AlertsClient, AlertsApiError, API } from '../../src/alerts/client.js';
import { runInCallScope, type CallScope } from '../../src/scope.js';
import { FakeAlertsApi, SERVICE_KEY } from './fakeAlertsApi.js';

let api: FakeAlertsApi;
let now = 0;

beforeEach (async () => {
    api = await new FakeAlertsApi ().start ();
    now = 1000000;
});
afterEach (async () => api.stop ());

const make = (options: any = {}) => new AlertsClient ({ 'baseUrl': api.url, 'apiKey': SERVICE_KEY, 'timeoutMs': 300, 'maxConcurrent': 16, 'now': () => now, ...options });
const failure = async (call: Promise<any>): Promise<AlertsApiError> => {
    try {
        await call;
    } catch (error) {
        assert.ok (error instanceof AlertsApiError);
        return error;
    }
    throw new Error ('did not fail');
};
const scope = (signal: AbortSignal): CallScope => ({ 'requestId': 'r', 'clientKey': 'ip:192.0.2.7', 'deadlineAt': 0, signal, 'upstreamCalls': 0, 'cache': new Set () });

test ('M1 client: five failures in a row stop the calls for ten seconds, then one probe decides', async () => {
    const client = make ();
    for (const kind of [ '500', 'cut' ] as const) {
        api.broken = kind;
        for (let i = 0; i < 5; i++) {
            assert.equal ((await failure (client.call ('GET', API + '/alerts'))).code, 'UNAVAILABLE');
        }
        const before = api.requests.length;
        const stopped = await failure (client.call ('GET', API + '/alerts'));
        assert.deepEqual ([ stopped.code, stopped.retryAfterSeconds, stopped.retryable, api.requests.length ], [ 'UNAVAILABLE', 10, true, before ]);
        now += 10001;
        await failure (client.call ('GET', API + '/alerts'));
        assert.equal (api.requests.length, before + 1, 'one probe');
        await failure (client.call ('GET', API + '/alerts'));
        assert.equal (api.requests.length, before + 1, 'which failed, so it is closed again');
        now += 10001;
        api.broken = 'no';
        const [ first, second ] = await Promise.allSettled ([ client.call ('POST', API + '/ids'), client.call ('POST', API + '/ids') ]);
        assert.equal (first.status, 'fulfilled');
        assert.equal (second.status, 'rejected', 'only one call goes out while it is being tried');
        await client.call ('POST', API + '/ids');
    }
});

test ('M1 client: refusals of the service never open the breaker', async () => {
    const client = make ();
    for (let i = 0; i < 12; i++) {
        assert.equal ((await failure (client.call ('GET', API + '/alerts'))).code, 'ALERTS_ID_NEEDED');
        assert.equal ((await failure (client.call ('POST', API + '/alerts/preview', { 'body': { 'kind': 'price', 'condition': 'x' } }))).code, 'INVALID_RULE');
    }
    await client.call ('POST', API + '/ids');
});

test ('M1 client: a slow service costs its own limit, and a write says that it may have been saved', async () => {
    api.broken = 'hang';
    const started = Date.now ();
    const read = await failure (make ().call ('GET', API + '/alerts'));
    assert.ok (Date.now () - started < 1500);
    assert.doesNotMatch (read.message, /may have been saved/);
    assert.doesNotMatch ((await failure (make ().call ('POST', API + '/alerts/preview', { 'body': {} }))).message, /may have been saved/, 'a preview saves nothing');
    assert.match ((await failure (make ().call ('POST', API + '/alerts', { 'body': {} }))).message, /did not answer in time.*may have been saved.*show_alerts/);
});

test ('M1 client: at most sixteen calls at once', async () => {
    api.delayMs = 100;
    const client = make ({ 'timeoutMs': 3000 });
    const all = await Promise.allSettled (Array.from ({ 'length': 20 }, () => client.call ('POST', API + '/ids')));
    assert.equal (all.filter ((item) => item.status === 'fulfilled').length, 16);
    assert.match (String ((all[19] as any).reason.message), /Too many alert calls/);
    api.delayMs = 0;
    await client.call ('POST', API + '/ids');
});

test ('M1 client: a caller that goes away ends its call and is no fault of the service', async () => {
    api.broken = 'hang';
    const client = make ({ 'timeoutMs': 5000 });
    for (let i = 0; i < 6; i++) {
        const gone = new AbortController ();
        setTimeout (() => gone.abort (), 20);
        await runInCallScope (scope (gone.signal), () => failure (client.call ('GET', API + '/alerts')));
    }
    api.broken = 'no';
    await client.call ('POST', API + '/ids');
});

test ('M1 client: no error holds the address of the service, the key or the bearer', async () => {
    const id = 'al_' + 'Q'.repeat (32);
    for (const kind of [ '500', 'cut' ] as const) {
        api.broken = kind;
        const error = await failure (make ().call ('POST', API + '/alerts', { 'bearer': id, 'body': { 'url': 'https://hooks.example.com/secret' } }));
        const text = JSON.stringify (error.envelope ()) + String (error.stack);
        for (const secret of [ id, SERVICE_KEY, api.url, 'hooks.example.com' ]) {
            assert.equal (text.includes (secret), false, kind);
        }
    }
});
