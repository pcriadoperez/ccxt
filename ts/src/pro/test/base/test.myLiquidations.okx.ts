// NO_AUTO_TRANSPILE

import assert from 'assert';
import ccxt from '../../../../ccxt.js';

// native ts test, intentionally not transpiled - with newUpdates = false the own
// liquidations must come from their own cache: public liquidations are other people's.
// Run: npx tsx ts/src/pro/test/base/test.myLiquidations.okx.ts

const BTC = { 'id': 'BTC-USDT-SWAP', 'symbol': 'BTC/USDT:USDT', 'base': 'BTC', 'quote': 'USDT', 'settle': 'USDT', 'baseId': 'BTC', 'quoteId': 'USDT', 'settleId': 'USDT', 'type': 'swap', 'spot': false, 'swap': true, 'future': false, 'option': false, 'contract': true, 'linear': true, 'inverse': false, 'contractSize': 1, 'precision': {}, 'limits': {}, 'info': {} };

async function testMyLiquidations () {
    const exchange: any = new ccxt.pro.okx ({ 'newUpdates': false, 'options': { 'newUpdates': false } });
    exchange.setMarkets ([ BTC ]);
    exchange.authenticate = async () => undefined;
    exchange.watchMultiple = async () => []; // no socket, the frames are handed to the handlers below
    const client = exchange.client ('wss://localhost');
    const row = (eventType: string) => ({ 'pTime': '1700000000000', 'eventType': eventType, 'balData': [], 'posData': [ { 'posId': '1', 'tradeId': '2', 'instId': 'BTC-USDT-SWAP', 'instType': 'SWAP', 'mgnMode': 'cross', 'posSide': 'long', 'pos': '10', 'ccy': 'USDT', 'avgPx': '100', 'uTime': '1700000000000' } ], 'trades': [] });
    // the other events of a frame must not hide the liquidation behind them
    exchange.handleMyLiquidation (client, { 'arg': { 'channel': 'balance_and_position' }, 'data': [ row ('filled'), row ('liquidation') ] });
    exchange.handleLiquidation (client, { 'arg': { 'channel': 'liquidation-orders', 'instType': 'SWAP' }, 'data': [ { 'details': [ { 'bkLoss': '0', 'bkPx': '90', 'ccy': '', 'posSide': 'short', 'side': 'buy', 'sz': '2', 'ts': '1700000000001' } ], 'instFamily': 'BTC-USDT', 'instId': 'BTC-USDT-SWAP', 'instType': 'SWAP', 'uly': 'BTC-USDT' } ] });
    const mine = await exchange.watchMyLiquidationsForSymbols ([ 'BTC/USDT:USDT' ]);
    assert (mine.length === 1, 'expected the one own liquidation, got ' + mine.length.toString ());
    assert (mine[0]['price'] === 100, 'expected the own liquidation, got one at ' + String (mine[0]['price']));
    assert (mine[0]['timestamp'] === 1700000000000, 'expected the time of the position');
    const all = await exchange.watchLiquidationsForSymbols ([ 'BTC/USDT:USDT' ]);
    assert (all.length === 1, 'expected the one public liquidation, got ' + all.length.toString ());
}

testMyLiquidations ().then (() => {
    console.log ('test.myLiquidations.okx passed');
    process.exit (0);
}).catch ((e) => {
    console.error (e);
    process.exit (1);
});
