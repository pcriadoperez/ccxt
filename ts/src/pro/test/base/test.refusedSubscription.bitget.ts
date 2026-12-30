// NO_AUTO_TRANSPILE
import assert from 'assert';
import bitget from '../../bitget.js';
import Client from '../../../base/ws/Client.js';
import { BadRequest } from '../../../base/errors.js';

// native ts test, intentionally not transpiled: it stubs the hand-written ws client. A
// subscription that bitget refuses must reject the waiting watch* call and be forgotten, so
// that a retry sends it again instead of waiting forever. The error frames were captured
// live. Exchange-specific, so it is a standalone `test.<name>.<exchangeid>.ts`
// file and is not wired into tests.init.ts, like test.refusedSubscription.hitbtc.ts.
// Run: npx tsx ts/src/pro/test/base/test.refusedSubscription.bitget.ts

const market = (id: string, symbol: string, base: string) => ({
    'id': id,
    'symbol': symbol,
    'base': base,
    'quote': 'USDT',
    'baseId': base,
    'quoteId': 'USDT',
    'type': 'spot',
    'spot': true,
    'margin': false,
    'swap': false,
    'future': false,
    'option': false,
    'contract': false,
    'active': true,
    'precision': { 'amount': 0.00001, 'price': 0.01 },
    'limits': {},
    'info': {},
});

function sleep (ms: number) {
    return new Promise ((resolve) => setTimeout (resolve, ms));
}

function installClient (exchange: any, url: string) {
    // a transport-less client: connect resolves at once and send records the frame
    const noop = () => {};
    const client: any = new Client (url, noop, noop, noop, noop, {});
    client.sentMessages = [];
    client.connect = () => {
        if (client.isConnected !== true) {
            client.isConnected = true;
            client.connected.resolve (url);
        }
        return client.connected;
    };
    client.send = async (message: any) => {
        client.sentMessages.push (message);
        return message;
    };
    exchange.clients[url] = client;
    return client;
}

function createExchange () {
    const exchange: any = new bitget ({
        'enableRateLimit': false,
    });
    exchange.setMarkets ([ market ('BTCUSDT', 'BTC/USDT', 'BTC'), market ('ETHUSDT', 'ETH/USDT', 'ETH') ]);
    exchange.clients = {};
    return exchange;
}

function track (promise: Promise<any>) {
    const outcome: any = { 'settled': false, 'error': undefined };
    promise.then (() => {
        outcome['settled'] = true;
    }, (e: any) => {
        outcome['settled'] = true;
        outcome['error'] = e;
    });
    return outcome;
}

async function waitForSent (client: any, count: number, label: string) {
    for (let i = 0; i < 50; i++) {
        if (client.sentMessages.length >= count) {
            return client.sentMessages[count - 1];
        }
        await sleep (1);
    }
    throw new Error (label + ': expected ' + count.toString () + ' sent frames, got ' + client.sentMessages.length.toString ());
}

async function testRefused (uta: boolean) {
    const exchange = createExchange ();
    const client = installClient (exchange, exchange.urls['api']['ws'][uta ? 'utaPublic' : 'public']);
    // an unrelated subscription, still waiting for data, must survive the refusal below
    const other = track (exchange.watchTicker ('ETH/USDT', { 'uta': uta }));
    await waitForSent (client, 1, 'watchTicker ETH/USDT');
    const refused = track (exchange.watchTicker ('BTC/USDT', { 'uta': uta }));
    const request = await waitForSent (client, 2, 'watchTicker BTC/USDT');
    const arg = request['args'][0];
    let frame: any = { 'event': 'error', 'arg': arg, 'code': 30001, 'msg': 'instType:SPOT,channel:ticker,instId:BTCUSDT,precision:null doesn\'t exist', 'op': 'subscribe' };
    if (uta) {
        frame = { 'event': 'error', 'code': 30001, 'msg': JSON.stringify (arg) + ' doesn\'t exist', 'connId': '0ac601fffe2331d1' };
    }
    exchange.handleMessage (client, frame);
    await sleep (1);
    assert (refused['error'] instanceof BadRequest, 'the refused watch must reject with BadRequest, got ' + String (refused['error']));
    assert (other['settled'] === false, 'a refusal must not reject the other subscriptions');
    const retry = track (exchange.watchTicker ('BTC/USDT', { 'uta': uta }));
    const retryRequest = await waitForSent (client, 3, 'watchTicker BTC/USDT retry');
    assert.deepStrictEqual (retryRequest['args'], request['args']);
    client.reject (new Error ('cleanup'));
    await sleep (1);
    assert (other['settled'] && retry['settled']);
}

async function testPrivateRefused () {
    const exchange = createExchange ();
    exchange.apiKey = 'test-api-key';
    exchange.secret = 'test-secret';
    exchange.password = 'test-password';
    const client = installClient (exchange, exchange.urls['api']['ws']['private']);
    const first = track (exchange.watchOrders ());
    await waitForSent (client, 1, 'login');
    exchange.handleMessage (client, { 'event': 'login', 'code': 0 });
    const request = await waitForSent (client, 2, 'watchOrders subscribe');
    exchange.handleMessage (client, { 'event': 'error', 'arg': request['args'][0], 'code': 30016, 'msg': 'Param error', 'op': 'subscribe' });
    await sleep (1);
    assert (first['error'] instanceof BadRequest, 'the refused watch must reject with BadRequest, got ' + String (first['error']));
    const retry = track (exchange.watchOrders ());
    const retryRequest = await waitForSent (client, 3, 'watchOrders retry');
    assert.deepStrictEqual (retryRequest['args'], request['args']);
    client.reject (new Error ('cleanup'));
    await sleep (1);
    assert (retry['settled']);
}

async function testBitgetRefusedSubscription () {
    await testRefused (false);
    await testRefused (true);
    await testPrivateRefused ();
}

export default testBitgetRefusedSubscription;

const invokedDirectly = process.argv[1] !== undefined && process.argv[1].indexOf ('test.refusedSubscription.bitget') !== -1;
if (invokedDirectly) {
    testBitgetRefusedSubscription ().then (() => {
        console.log ('test.refusedSubscription.bitget passed');
    }).catch ((e) => {
        console.error (e);
        process.exit (1);
    });
}
