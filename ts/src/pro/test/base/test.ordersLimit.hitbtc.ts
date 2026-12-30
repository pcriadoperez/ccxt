// NO_AUTO_TRANSPILE

import assert from 'assert';
import ccxt from '../../../../ccxt.js';

// native ts test, intentionally not transpiled - without an ordersLimit option the
// order cache must still stop at 1000 orders, or it grows for as long as the bot runs.
// Run: npx tsx ts/src/pro/test/base/test.ordersLimit.hitbtc.ts

const COUNT = 1100;

const orderFrame = (i: string) => ({ 'method': 'spot_order_update', 'params': { 'id': i, 'client_order_id': i, 'symbol': 'BTCUSDT', 'side': 'buy', 'status': 'new', 'type': 'limit', 'time_in_force': 'GTC', 'quantity': '1', 'quantity_cumulative': '0', 'price': '1', 'created_at': '2021-07-02T22:52:32.864Z', 'updated_at': '2021-07-02T22:52:32.864Z' } });

const exchange: any = new ccxt.pro.hitbtc ();
const client = exchange.client ('wss://localhost');
for (let i = 0; i < COUNT; i++) {
    exchange.handleOrder (client, orderFrame (i.toString ()));
}
assert (exchange.orders.length === 1000, 'expected 1000 orders, got ' + exchange.orders.length.toString ());
assert (exchange.orders[999]['id'] === (COUNT - 1).toString (), 'must keep the newest order');
console.log ('test.ordersLimit.hitbtc passed');
process.exit (0);
