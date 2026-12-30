// NO_AUTO_TRANSPILE
import assert from 'assert';
import okx from '../../okx.js';
import Client from '../../../base/ws/Client.js';
import { BadRequest } from '../../../base/errors.js';

// native ts test, intentionally not transpiled: it stubs the hand-written ws client. A
// subscription that okx refuses must reject the waiting watch* call and be forgotten, so
// that a retry sends it again instead of waiting forever. The error frame was captured
// live. Exchange-specific, so it is a standalone `test.<name>.<exchangeid>.ts`
// file and is not wired into tests.init.ts, like test.refusedSubscription.hitbtc.ts.
// Run: npx tsx ts/src/pro/test/base/test.refusedSubscription.okx.ts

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
    const exchange: any = new okx ({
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

async function testOkxRefusedSubscription () {
    const exchange = createExchange ();
    const client = installClient (exchange, exchange.getUrl ('tickers', 'public'));
    // an unrelated subscription, still waiting for data, must survive the refusal below
    const other = track (exchange.watchTicker ('ETH/USDT'));
    await waitForSent (client, 1, 'watchTicker ETH/USDT');
    const params = { 'channel': 'nope' };
    const refused = track (exchange.watchTicker ('BTC/USDT', params));
    const request = await waitForSent (client, 2, 'watchTicker BTC/USDT');
    const frame = {
        'event': 'error',
        'msg': 'Subscribe failed, wrong URL or channel:nope,instId:BTC-USDT doesn\'t exist. Please use the correct URL, channel and parameters referring to API document.',
        'code': '60018',
        'connId': 'a3a04e40',
        'id': request['id'],
    };
    exchange.handleMessage (client, frame);
    await sleep (1);
    assert (refused['error'] instanceof BadRequest, 'the refused watch must reject with BadRequest, got ' + String (refused['error']));
    assert (other['settled'] === false, 'a refusal must not reject the other subscriptions');
    const retry = track (exchange.watchTicker ('BTC/USDT', params));
    const retryRequest = await waitForSent (client, 3, 'watchTicker BTC/USDT retry');
    assert.notStrictEqual (retryRequest['id'], request['id'], 'the retry must send a new subscribe request');
    client.reject (new Error ('cleanup'));
    await sleep (1);
    assert (other['settled'] && retry['settled']);
}

export default testOkxRefusedSubscription;

const invokedDirectly = process.argv[1] !== undefined && process.argv[1].indexOf ('test.refusedSubscription.okx') !== -1;
if (invokedDirectly) {
    testOkxRefusedSubscription ().then (() => {
        console.log ('test.refusedSubscription.okx passed');
    }).catch ((e) => {
        console.error (e);
        process.exit (1);
    });
}
