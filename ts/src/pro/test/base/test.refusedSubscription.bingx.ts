// NO_AUTO_TRANSPILE
import assert from 'assert';
import bingx from '../../bingx.js';
import Client from '../../../base/ws/Client.js';
import { BadRequest } from '../../../base/errors.js';

// native ts test, intentionally not transpiled: it stubs the hand-written ws client. A
// subscription that bingx refuses must reject the waiting watch* call and be forgotten, so
// that a retry sends it again instead of waiting forever. The error frame was captured
// live. Exchange-specific, so it is a standalone `test.<name>.<exchangeid>.ts`
// file and is not wired into tests.init.ts, like test.refusedSubscription.hitbtc.ts.
// Run: npx tsx ts/src/pro/test/base/test.refusedSubscription.bingx.ts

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
    const exchange: any = new bingx ({
        'enableRateLimit': false,
    });
    exchange.setMarkets ([ market ('BTC-USDT', 'BTC/USDT', 'BTC'), market ('ETH-USDT', 'ETH/USDT', 'ETH') ]);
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

async function testBingxRefusedSubscription () {
    const exchange = createExchange ();
    const client = installClient (exchange, exchange.urls['api']['ws']['spot']);
    // an unrelated subscription, still waiting for data, must survive the refusal below
    const other = track (exchange.watchTicker ('ETH/USDT'));
    await waitForSent (client, 1, 'watchTicker ETH/USDT');
    const refused = track (exchange.watchTicker ('BTC/USDT'));
    const request = await waitForSent (client, 2, 'watchTicker BTC/USDT');
    const frame = { 'code': 100400, 'id': request['id'], 'msg': 'dataType is error: NOPE-NOPE@ticker', 'timestamp': 1798672719351 };
    exchange.handleMessage (client, frame);
    await sleep (1);
    assert (refused['error'] instanceof BadRequest, 'the refused watch must reject with BadRequest, got ' + String (refused['error']));
    assert (other['settled'] === false, 'a refusal must not reject the other subscriptions');
    const retry = track (exchange.watchTicker ('BTC/USDT'));
    const retryRequest = await waitForSent (client, 3, 'watchTicker BTC/USDT retry');
    assert.notStrictEqual (retryRequest['id'], request['id'], 'the retry must send a new subscribe request');
    await sleep (1);
    assert (retry['settled'] === false, 'the retry must wait for its own answer, not fail with the previous refusal');
    client.reject (new Error ('cleanup'));
    await sleep (1);
    assert (other['settled'] && retry['settled']);
}

export default testBingxRefusedSubscription;

const invokedDirectly = process.argv[1] !== undefined && process.argv[1].indexOf ('test.refusedSubscription.bingx') !== -1;
if (invokedDirectly) {
    testBingxRefusedSubscription ().then (() => {
        console.log ('test.refusedSubscription.bingx passed');
    }).catch ((e) => {
        console.error (e);
        process.exit (1);
    });
}
