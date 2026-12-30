// NO_AUTO_TRANSPILE

import assert from 'assert';
import ccxt from '../../../../ccxt.js';

// native ts test, intentionally not transpiled - with newUpdates = false the own
// liquidations must come from their own cache: public liquidations are other people's.
// Run: npx tsx ts/src/pro/test/base/test.myLiquidations.binance.ts

const BTC = { 'id': 'BTCUSDT', 'symbol': 'BTC/USDT:USDT', 'base': 'BTC', 'quote': 'USDT', 'settle': 'USDT', 'baseId': 'BTC', 'quoteId': 'USDT', 'settleId': 'USDT', 'type': 'swap', 'spot': false, 'swap': true, 'future': false, 'option': false, 'contract': true, 'linear': true, 'inverse': false, 'contractSize': 1, 'precision': {}, 'limits': {}, 'info': {} };

async function testMyLiquidations () {
    const exchange: any = new ccxt.pro.binance ({ 'newUpdates': false, 'options': { 'newUpdates': false } });
    exchange.setMarkets ([ BTC ]);
    exchange.authenticate = async () => undefined;
    exchange.getPrivateWsUrl = () => 'wss://localhost';
    exchange.watchMultiple = async () => []; // no socket, the frames are handed to the handlers below
    const client = exchange.client ('wss://localhost');
    const order = { 's': 'BTCUSDT', 'S': 'SELL', 'o': 'LIQUIDATION', 'q': '1', 'z': '1', 'l': '1', 'L': '100', 'p': '100', 'ap': '100', 'T': 1700000000000 };
    exchange.handleMyLiquidation (client, order);
    exchange.handleLiquidation (client, { 'e': 'forceOrder', 'E': 1700000000001, 'o': { 's': 'BTCUSDT', 'S': 'BUY', 'o': 'LIMIT', 'q': '2', 'p': '90', 'ap': '90', 'X': 'FILLED', 'l': '2', 'z': '2', 'T': 1700000000001 } });
    const mine = await exchange.watchMyLiquidationsForSymbols ([ 'BTC/USDT:USDT' ]);
    assert (mine.length === 1, 'expected the one own liquidation, got ' + mine.length.toString ());
    assert (mine[0]['price'] === 100, 'expected the own liquidation, got one at ' + String (mine[0]['price']));
    const all = await exchange.watchLiquidationsForSymbols ([ 'BTC/USDT:USDT' ]);
    assert (all.length === 1, 'expected the one public liquidation, got ' + all.length.toString ());
}

testMyLiquidations ().then (() => {
    console.log ('test.myLiquidations.binance passed');
    process.exit (0);
}).catch ((e) => {
    console.error (e);
    process.exit (1);
});
