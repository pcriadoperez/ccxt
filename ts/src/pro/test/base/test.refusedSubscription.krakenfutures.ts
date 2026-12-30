// NO_AUTO_TRANSPILE
import assert from 'assert';
import krakenfutures from '../../krakenfutures.js';
import Client from '../../../base/ws/Client.js';
import { ExchangeError } from '../../../base/errors.js';

// native ts test, intentionally not transpiled: it stubs the hand-written ws client. A
// subscription that krakenfutures refuses must reject the waiting watch* call and be forgotten, so
// that a retry sends it again instead of waiting forever. The error frame was captured
// live. Exchange-specific, so it is a standalone `test.<name>.<exchangeid>.ts`
// file and is not wired into tests.init.ts, like test.refusedSubscription.hitbtc.ts.
// Run: npx tsx ts/src/pro/test/base/test.refusedSubscription.krakenfutures.ts

const market = (id: string, symbol: string, base: string) => ({
    'id': id,
    'symbol': symbol,
    'base': base,
    'quote': 'USD',
    'baseId': base,
    'quoteId': 'USD',
    'settle': 'USD',
    'settleId': 'USD',
    'type': 'swap',
    'spot': false,
    'margin': false,
    'swap': true,
    'future': false,
    'option': false,
    'contract': true,
    'linear': true,
    'inverse': false,
    'contractSize': 1,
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
    const exchange: any = new krakenfutures ({
        'enableRateLimit': false,
    });
    exchange.setMarkets ([ market ('PF_XBTUSD', 'BTC/USD:USD', 'BTC'), market ('PF_ETHUSD', 'ETH/USD:USD', 'ETH') ]);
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

async function testKrakenfuturesRefusedSubscription () {
    const exchange = createExchange ();
    const client = installClient (exchange, exchange.urls['api']['ws']);
    // an unrelated subscription, still waiting for data, must survive the refusal below
    const other = track (exchange.watchTrades ('ETH/USD:USD'));
    await waitForSent (client, 1, 'watchTrades ETH/USD:USD');
    const refused = track (exchange.watchTrades ('BTC/USD:USD'));
    const request = await waitForSent (client, 2, 'watchTrades BTC/USD:USD');
    const frame = { 'event': 'alert', 'message': "Couldn't subscribe to invalid product `PF_XBTUSD`" };
    exchange.handleMessage (client, frame);
    await sleep (1);
    assert (refused['error'] instanceof ExchangeError, 'the refused watch must reject with ExchangeError, got ' + String (refused['error']));
    assert (other['settled'] === false, 'a refusal must not reject the other subscriptions');
    const retry = track (exchange.watchTrades ('BTC/USD:USD'));
    const retryRequest = await waitForSent (client, 3, 'watchTrades BTC/USD:USD retry');
    assert.deepStrictEqual (retryRequest, request, 'the retry must send a new subscribe request');
    await sleep (1);
    assert (retry['settled'] === false, 'the retry must wait for its own answer, not fail with the previous refusal');
    client.reject (new Error ('cleanup'));
    await sleep (1);
    assert (other['settled'] && retry['settled']);
}

export default testKrakenfuturesRefusedSubscription;

const invokedDirectly = process.argv[1] !== undefined && process.argv[1].indexOf ('test.refusedSubscription.krakenfutures') !== -1;
if (invokedDirectly) {
    testKrakenfuturesRefusedSubscription ().then (() => {
        console.log ('test.refusedSubscription.krakenfutures passed');
    }).catch ((e) => {
        console.error (e);
        process.exit (1);
    });
}
