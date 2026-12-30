// NO_AUTO_TRANSPILE
import assert from 'assert';
import dydx from '../../dydx.js';
import Client from '../../../base/ws/Client.js';
import { ExchangeError } from '../../../base/errors.js';

// native ts test, intentionally not transpiled: it stubs the hand-written ws client. A
// subscription that dydx refuses must reject the waiting watch* call and be forgotten, so
// that a retry sends it again instead of waiting forever. The error frame was captured
// live. Exchange-specific, so it is a standalone `test.<name>.<exchangeid>.ts`
// file and is not wired into tests.init.ts, like test.refusedSubscription.hitbtc.ts.
// Run: npx tsx ts/src/pro/test/base/test.refusedSubscription.dydx.ts

const market = (id: string, symbol: string, base: string) => ({
    'id': id,
    'symbol': symbol,
    'base': base,
    'quote': 'USDC',
    'baseId': base,
    'quoteId': 'USDC',
    'settle': 'USDC',
    'settleId': 'USDC',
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
    const exchange: any = new dydx ({
        'enableRateLimit': false,
    });
    exchange.setMarkets ([ market ('BTC-USD', 'BTC/USDC:USDC', 'BTC'), market ('ETH-USD', 'ETH/USDC:USDC', 'ETH') ]);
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

async function testDydxRefusedSubscription () {
    const exchange = createExchange ();
    const client = installClient (exchange, exchange.urls['api']['ws']);
    // an unrelated subscription, still waiting for data, must survive the refusal below
    const other = track (exchange.watchTrades ('ETH/USDC:USDC'));
    await waitForSent (client, 1, 'watchTrades ETH/USDC:USDC');
    const refused = track (exchange.watchTrades ('BTC/USDC:USDC'));
    const request = await waitForSent (client, 2, 'watchTrades BTC/USDC:USDC');
    const frame = { 'type': 'error', 'message': 'Invalid subscription id for channel: (v4_trades-BTC-USD)', 'connection_id': '9011edff-d8f7-47fc-bbc6-0c7b5ba7dfae', 'message_id': 1 };
    exchange.handleMessage (client, frame);
    await sleep (1);
    assert (refused['error'] instanceof ExchangeError, 'the refused watch must reject with ExchangeError, got ' + String (refused['error']));
    assert (other['settled'] === false, 'a refusal must not reject the other subscriptions');
    const retry = track (exchange.watchTrades ('BTC/USDC:USDC'));
    const retryRequest = await waitForSent (client, 3, 'watchTrades BTC/USDC:USDC retry');
    assert.deepStrictEqual (retryRequest, request, 'the retry must send a new subscribe request');
    await sleep (1);
    assert (retry['settled'] === false, 'the retry must wait for its own answer, not fail with the previous refusal');
    client.reject (new Error ('cleanup'));
    await sleep (1);
    assert (other['settled'] && retry['settled']);
}

export default testDydxRefusedSubscription;

const invokedDirectly = process.argv[1] !== undefined && process.argv[1].indexOf ('test.refusedSubscription.dydx') !== -1;
if (invokedDirectly) {
    testDydxRefusedSubscription ().then (() => {
        console.log ('test.refusedSubscription.dydx passed');
    }).catch ((e) => {
        console.error (e);
        process.exit (1);
    });
}
