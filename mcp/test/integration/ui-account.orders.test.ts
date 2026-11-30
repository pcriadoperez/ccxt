import { test } from 'node:test';
import assert from 'node:assert/strict';
import { AccountExchange } from '../helpers/fake-ccxt.js';
import { assertNoInfo, callRaw, callsTo, connectAccount as connect } from '../helpers/ui-client.js';

// The account views over a real client <-> server pair (see test/helpers/ui-client.ts). This
// file: show_orders.

test ('show_orders: open orders newest first for the view; counts and compact rows for the model', async () => {
    const client = await connect ();
    const { result, envelope, structured } = await callRaw (client, 'show_orders', { 'account': 'main' });
    assert.equal (result.isError, undefined);
    assert.equal (envelope.ok, true);
    assert.equal (structured.view, 'orders');
    assert.equal (structured.ui, 'displayed');
    assert.equal (structured.account, 'main');
    assert.equal (structured.environment, 'live');
    assert.equal (structured.exchangeName, 'Fakex');
    assert.equal (structured.status, 'open');
    assert.equal (structured.limit, 50);
    assert.equal (structured.hasMore, false);
    assert.ok (!('symbol' in structured));
    // newest first, the undated order last
    assert.deepEqual (structured.orders.map ((order: any) => order.id), [ 'o-3', 'o-2', 'o-market', 'o-eth', 'o-undated' ]);
    // the market order has no price: it is absent, not 0 or null
    const market = structured.orders.find ((order: any) => order.id === 'o-market');
    assert.ok (!('price' in market));
    assert.deepEqual (structured.orders[0], { 'id': 'o-3', 'datetime': '2023-11-14T22:13:23.000Z', 'symbol': 'BTC/USDT', 'type': 'limit', 'side': 'buy', 'status': 'open', 'timestamp': 1700000003000, 'price': 48000, 'amount': 0.01, 'filled': 0, 'remaining': 0.01 });
    assert.deepEqual (envelope.data, structured.summary);
    assert.deepEqual (envelope.data.bySide, { 'buy': 3, 'sell': 2 });
    assert.deepEqual (envelope.data.byStatus, { 'open': 5 });
    assert.equal (envelope.data.count, 5);
    assert.deepEqual (envelope.data.orders[0], { 'id': 'o-3', 'symbol': 'BTC/USDT', 'side': 'buy', 'type': 'limit', 'price': 48000, 'amount': 0.01, 'filled': 0, 'status': 'open' });
    assert.equal (envelope.meta.account, 'main');
    assert.equal (envelope.meta.status, 'open');
    assert.equal (envelope.meta.count, 5);
    assert.equal (envelope.meta.hasMore, false);
    assert.match (envelope.meta.notice, /displayed to the user/);
    assertNoInfo (result, 'show_orders');
    await client.close ();
});

test ('show_orders: symbol, since, limit and params reach the exchange; a full page reports hasMore and stays compact', async () => {
    const client = await connect ();
    const { envelope, structured } = await callRaw (client, 'show_orders', { 'account': 'main', 'status': 'all', 'symbol': 'BTC/USDT', 'since': '2023-11-14T00:00:00Z', 'limit': 30, 'params': { 'subAccount': 'x' } });
    assert.deepEqual (callsTo ('fetchOrders'), [ [ 'fetchOrders', [ 'BTC/USDT', Date.parse ('2023-11-14T00:00:00Z'), 30, { 'subAccount': 'x' } ] ] ]);
    assert.equal (structured.orders.length, 30);
    assert.equal (structured.symbol, 'BTC/USDT');
    assert.equal (structured.hasMore, true);
    assert.equal (envelope.meta.hasMore, true);
    assert.equal (envelope.data.orders.length, 10);
    assert.equal (envelope.meta.omitted, 20);
    assert.match (envelope.meta.notice, /the list reached the limit: more orders may exist/);
    // a limit over the max is clamped and said so
    const clamped = await callRaw (client, 'show_orders', { 'account': 'main', 'status': 'all', 'limit': 500 });
    assert.deepEqual (clamped.envelope.meta.limitClamped, { 'requested': 500, 'applied': 200 });
    assert.equal (clamped.structured.limit, 200);
    assert.match (clamped.envelope.meta.notice, /limit 500 was clamped to 200/);
    await client.close ();
});

test ('show_orders: status resolves to the same methods and fallbacks as get_orders', async () => {
    const client = await connect ();
    const closed = await callRaw (client, 'show_orders', { 'account': 'main', 'status': 'closed' });
    assert.deepEqual (closed.structured.orders.map ((order: any) => order.id), [ 'c-1' ]);
    assert.deepEqual (callsTo ('fetchClosedOrders').length, 1);
    // no fetchCanceledOrders: the combined fallback, filtered to the status asked for
    const canceled = await callRaw (client, 'show_orders', { 'account': 'main', 'status': 'canceled' });
    assert.deepEqual (canceled.structured.orders.map ((order: any) => order.id), [ 'x-1' ]);
    assert.deepEqual (canceled.envelope.data.byStatus, { 'canceled': 1 });
    // an unknown status is refused by the schema before anything is fetched
    const before = AccountExchange.calls.length;
    const unknown: any = await client.callTool ({ 'name': 'show_orders', 'arguments': { 'account': 'main', 'status': 'pending' } });
    assert.equal (unknown.isError, true);
    assert.equal (AccountExchange.calls.length, before);
    await client.close ();
});

test ('show_orders: a status the exchange cannot list is NOT_SUPPORTED, like get_orders', async () => {
    class OpenOnly extends AccountExchange {
        constructor (config: Record<string, any> = {}) {
            super (config);
            this.has = { ...this.has, 'fetchOrders': false };
        }
    }
    const client = await connect ({ 'exchangeClass': OpenOnly });
    const view = await callRaw (client, 'show_orders', { 'account': 'main', 'status': 'all' });
    const data = await callRaw (client, 'get_orders', { 'account': 'main', 'status': 'all' });
    assert.equal (view.result.isError, true);
    assert.equal (view.envelope.error.code, 'NOT_SUPPORTED');
    assert.deepEqual (view.envelope.error, data.envelope.error);
    assert.ok (!('structuredContent' in view.result));
    await client.close ();
});

test ('get_orders and show_orders return the same rows for the same inputs', async () => {
    const client = await connect ();
    const data = await callRaw (client, 'get_orders', { 'account': 'main', 'symbol': 'BTC/USDT' });
    const view = await callRaw (client, 'show_orders', { 'account': 'main', 'symbol': 'BTC/USDT' });
    const byId = (rows: any[]) => Object.fromEntries (rows.map ((row) => [ row.id, row ]));
    assert.deepEqual (byId (view.structured.orders), byId (data.envelope.data));
    await client.close ();
});

test ('show_orders: values of the wrong type are left out of the view, never shown as something else', async () => {
    class Sloppy extends AccountExchange {
        async fetchOpenOrders (): Promise<any> {
            return [ { 'id': 12345, 'symbol': 'BTC/USDT', 'side': 'buy', 'type': 'limit', 'price': 'NaN', 'amount': null, 'filled': Number.NaN, 'status': 'open', 'postOnly': 'yes', 'fee': { 'cost': '1', 'currency': 'USDT' } } ];
        }
    }
    const client = await connect ({ 'exchangeClass': Sloppy });
    const { envelope, structured } = await callRaw (client, 'show_orders', { 'account': 'main' });
    assert.equal (envelope.ok, true);
    assert.deepEqual (structured.orders, [ { 'id': '12345', 'symbol': 'BTC/USDT', 'type': 'limit', 'side': 'buy', 'status': 'open' } ]);
    await client.close ();
});

test ('show_orders: no orders is an ok, empty view', async () => {
    class None extends AccountExchange {
        async fetchOpenOrders (): Promise<any> {
            return [];
        }
    }
    const client = await connect ({ 'exchangeClass': None });
    const { envelope, structured } = await callRaw (client, 'show_orders', { 'account': 'main', 'symbol': 'LTC/USDT' });
    assert.equal (envelope.ok, true);
    assert.deepEqual (structured.orders, []);
    assert.deepEqual (envelope.data, { 'count': 0, 'bySide': {}, 'byStatus': {}, 'orders': [] });
    await client.close ();
});
