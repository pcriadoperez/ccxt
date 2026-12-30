// NO_AUTO_TRANSPILE

import assert from 'assert';
import { NetworkError } from '../../../base/errors.js';
import ccxt from '../../../../ccxt.js';

// native ts test, intentionally not transpiled - watchPositions and watchBalance load a
// snapshot over rest in the background and wait for it. when that request fails, the
// waiting call must get the error (it used to hang forever), the future must be gone, so
// that the next call loads again, and nothing may be left to crash the process when
// nobody waits. no watch* calls: exchange.client (url) never dials a socket.
// Run: npx tsx ts/src/pro/test/base/test.snapshotFailure.ts

const LOADERS: any = {
    'apex': [ 'loadPositionsSnapshot' ],
    'aster': [ 'loadBalanceSnapshot', 'loadPositionsSnapshot' ],
    'binance': [ 'loadBalanceSnapshot', 'loadPositionsSnapshot' ],
    'bingx': [ 'loadBalanceSnapshot', 'loadPositionsSnapshot' ],
    'bybit': [ 'loadPositionsSnapshot' ],
    'cryptocom': [ 'loadPositionsSnapshot' ],
    'gate': [ 'loadPositionsSnapshot' ],
    'hashkey': [ 'loadBalanceSnapshot' ],
    'kucoin': [ 'loadBalanceSnapshot', 'loadPositionsSnapshot', 'loadPositionSnapshot' ],
    'modetrade': [ 'loadPositionsSnapshot' ],
    'poloniex': [ 'loadBalanceSnapshot' ],
    'polymarket': [ 'loadBalanceSnapshot', 'loadPositionsSnapshot' ],
    'toobit': [ 'loadBalanceSnapshot', 'loadPositionsSnapshot' ],
    'weex': [ 'loadBalanceSnapshot', 'loadPositionsSnapshot' ],
    'whitebit': [ 'loadBalanceSnapshot' ],
    'woo': [ 'loadPositionsSnapshot' ],
    'woofipro': [ 'loadPositionsSnapshot' ],
    'xt': [ 'loadPositionsSnapshot' ],
};

const HASH = 'snapshot';

function timeout (ms: number) {
    return new Promise ((resolve) => setTimeout (() => resolve ('timeout'), ms));
}

function createExchange (id: string) {
    const classes: any = (id in ccxt.pro) ? ccxt.pro : (ccxt as any).prediction;
    const exchange = new classes[id] ();
    const fail = async () => {
        throw new NetworkError ('the snapshot failed');
    };
    exchange.fetchBalance = fail;
    exchange.fetchPositions = fail;
    exchange.fetchPosition = fail;
    return exchange;
}

async function testLoader (id: string, loader: string) {
    const label = id + ' ' + loader;
    const exchange = createExchange (id);
    const client = exchange.client ('wss://localhost/' + id);
    // somebody waits for the snapshot
    const waiting = client.future (HASH).then (() => 'resolved', (e: any) => e);
    exchange.spawn (exchange[loader], client, HASH, 'swap', false);
    const result = await Promise.race ([ waiting, timeout (1000) ]);
    assert (result instanceof NetworkError, label + ': the waiting call must get the error, got ' + String (result));
    assert (!(HASH in client.futures), label + ': the failed future must be gone, so that the next call loads again');
    // nobody waits for the snapshot
    client.future (HASH);
    exchange.spawn (exchange[loader], client, HASH, 'swap', false);
    await timeout (5);
    assert (!(HASH in client.futures), label + ': the failed future must be gone when nobody waits');
    assert (Object.keys (client.rejections).length === 0, label + ': no error may be kept for a later call');
}

async function testSnapshotFailure () {
    const unhandled: any[] = [];
    const listener = (e: any) => {
        unhandled.push (e);
    };
    process.on ('unhandledRejection', listener);
    const ids = Object.keys (LOADERS);
    for (let i = 0; i < ids.length; i++) {
        const loaders = LOADERS[ids[i]];
        for (let j = 0; j < loaders.length; j++) {
            await testLoader (ids[i], loaders[j]);
        }
    }
    await timeout (20);
    process.off ('unhandledRejection', listener);
    assert (unhandled.length === 0, 'a failed snapshot must not crash the process: ' + String (unhandled[0]));
}

export default testSnapshotFailure;

const invokedDirectly = process.argv[1] !== undefined && process.argv[1].indexOf ('test.snapshotFailure') !== -1;
if (invokedDirectly) {
    testSnapshotFailure ().then (() => {
        console.log ('test.snapshotFailure passed');
        process.exit (0);
    }).catch ((e) => {
        console.error (e);
        process.exit (1);
    });
}
