import { test } from 'node:test';
import assert from 'node:assert/strict';
import { AccountExchange } from '../helpers/fake-ccxt.js';
import { assertNoInfo, callRaw, callsTo, connectAccount as connect } from '../helpers/ui-client.js';

// The account views over a real client <-> server pair (see test/helpers/ui-client.ts). This
// file: show_positions.

test ('show_positions: open positions for the view; count, PnL total and compact rows for the model', async () => {
    const client = await connect ();
    const { result, envelope, structured } = await callRaw (client, 'show_positions', { 'account': 'main' });
    assert.equal (result.isError, undefined);
    assert.equal (envelope.ok, true);
    assert.equal (structured.view, 'positions');
    assert.equal (structured.account, 'main');
    assert.equal (structured.environment, 'live');
    // closed ones (zero contracts, zero notional) and nulls are dropped, as get_positions does
    assert.deepEqual (structured.positions.map ((row: any) => row.symbol), [ 'BTC/USDT:USDT', 'ETH/USDT:USDT', 'DOGE/USDT:USDT' ]);
    assert.deepEqual (structured.positions[0], { 'symbol': 'BTC/USDT:USDT', 'side': 'long', 'marginMode': 'cross', 'contracts': 2, 'contractSize': 1, 'entryPrice': 100, 'markPrice': 110, 'unrealizedPnl': 20.5, 'leverage': 5 });
    // contracts sent as a string is not a number the view can trust: left out; a null
    // liquidation price is absent, never 0
    const doge = structured.positions[2];
    assert.ok (!('contracts' in doge) && !('liquidationPrice' in doge));
    assert.deepEqual (structured.pnlTotals, [ { 'currency': 'USDT', 'positions': 3, 'unrealizedPnl': -9.25 } ]);
    assert.deepEqual (envelope.data, structured.summary);
    assert.equal (envelope.data.count, 3);
    assert.equal (envelope.data.unrealizedPnl, -9.25);
    assert.equal (envelope.data.unrealizedPnlCurrency, 'USDT');
    assert.deepEqual (envelope.data.positions[1], { 'symbol': 'ETH/USDT:USDT', 'side': 'short', 'contracts': 3, 'entryPrice': 100, 'markPrice': 110, 'unrealizedPnl': -30.25, 'leverage': 5 });
    assert.equal (envelope.meta.count, 3);
    assert.match (envelope.meta.notice, /displayed to the user/);
    assertNoInfo (result, 'show_positions');
    await client.close ();
});

test ('show_positions: symbols, marketType and params reach fetchPositions; a missing PnL leaves the total out', async () => {
    class Silent extends AccountExchange {
        async fetchPositions (symbols?: string[], params: any = {}): Promise<any> {
            const positions = await super.fetchPositions (symbols, params);
            return positions.map ((row: any) => ((row?.symbol === 'ETH/USDT:USDT') ? { ...row, 'unrealizedPnl': undefined } : row));
        }
    }
    const client = await connect ({ 'exchangeClass': Silent });
    const { envelope, structured } = await callRaw (client, 'show_positions', { 'account': 'main', 'symbols': [ 'BTC/USDT:USDT', 'ETH/USDT:USDT' ], 'marketType': 'swap', 'params': { 'subType': 'linear' } });
    assert.deepEqual (callsTo ('fetchPositions'), [ [ 'fetchPositions', [ [ 'BTC/USDT:USDT', 'ETH/USDT:USDT' ], { 'subType': 'linear', 'type': 'swap' } ] ] ]);
    assert.equal (structured.positions.length, 2);
    assert.deepEqual (structured.pnlTotals, [ { 'currency': 'USDT', 'positions': 2 } ]);
    assert.ok (!('unrealizedPnl' in envelope.data), 'a partial sum must not read as the total');
    assert.match (envelope.meta.notice, /no unrealized PnL total for USDT: not every position reports it/);
    await client.close ();
});

test ('show_positions: PnL in different settle currencies is totalled per currency, never added up', async () => {
    class Mixed extends AccountExchange {
        constructor (config: Record<string, any> = {}) {
            super (config);
            this.markets = { ...this.markets, 'BTC/USD:BTC': { ...this.markets['BTC/USDT'], 'symbol': 'BTC/USD:BTC', 'quote': 'USD', 'settle': 'BTC', 'contract': true, 'inverse': true } };
        }

        async fetchPositions (): Promise<any> {
            return [
                { 'symbol': 'BTC/USDT:USDT', 'side': 'long', 'contracts': 1, 'unrealizedPnl': 150 },
                { 'symbol': 'BTC/USD:BTC', 'side': 'short', 'contracts': 10, 'unrealizedPnl': -0.02 },
                // a market this instance did not load: the settle currency is read from the symbol
                { 'symbol': 'ETH/USDC:USDC', 'side': 'long', 'contracts': 2, 'unrealizedPnl': 5 },
            ];
        }
    }
    const client = await connect ({ 'exchangeClass': Mixed });
    const { envelope, structured } = await callRaw (client, 'show_positions', { 'account': 'main' });
    assert.deepEqual (structured.pnlTotals, [
        { 'currency': 'USDT', 'positions': 1, 'unrealizedPnl': 150 },
        { 'currency': 'BTC', 'positions': 1, 'unrealizedPnl': -0.02 },
        { 'currency': 'USDC', 'positions': 1, 'unrealizedPnl': 5 },
    ]);
    assert.ok (!('unrealizedPnl' in envelope.data));
    assert.deepEqual (envelope.data.unrealizedPnlByCurrency, { 'USDT': 150, 'BTC': -0.02, 'USDC': 5 });
    assert.match (envelope.meta.notice, /positions settle in 3 currencies \(USDT, BTC, USDC\): unrealized PnL is totalled per currency/);
    await client.close ();
});

test ('show_positions: no positions is an ok, empty view without a PnL total', async () => {
    class Flat extends AccountExchange {
        async fetchPositions (): Promise<any> {
            return [];
        }
    }
    const client = await connect ({ 'exchangeClass': Flat });
    const { envelope, structured } = await callRaw (client, 'show_positions', { 'account': 'main' });
    assert.equal (envelope.ok, true);
    assert.deepEqual (structured.positions, []);
    assert.deepEqual (structured.pnlTotals, []);
    assert.deepEqual (envelope.data, { 'count': 0, 'positions': [] });
    await client.close ();
});

test ('get_positions and show_positions return the same rows — and the same NOT_SUPPORTED on a spot-only exchange', async () => {
    const client = await connect ();
    const data = await callRaw (client, 'get_positions', { 'account': 'main' });
    const view = await callRaw (client, 'show_positions', { 'account': 'main' });
    // the one difference: contracts sent as a string ('7') is in get_positions, not in the view
    const expected = data.envelope.data.map ((row: any) => ((typeof row.contracts === 'string') ? (({ contracts, ...rest }) => rest) (row) : row));
    assert.deepEqual (view.structured.positions, expected);
    await client.close ();
    class SpotOnly extends AccountExchange {
        constructor (config: Record<string, any> = {}) {
            super (config);
            this.has = { ...this.has, 'fetchPositions': false };
        }
    }
    const spot = await connect ({ 'exchangeClass': SpotOnly });
    const viewError = await callRaw (spot, 'show_positions', { 'account': 'main' });
    const dataError = await callRaw (spot, 'get_positions', { 'account': 'main' });
    assert.equal (viewError.envelope.error.code, 'NOT_SUPPORTED');
    assert.deepEqual (viewError.envelope.error, dataError.envelope.error);
    assert.ok (!('structuredContent' in viewError.result));
    await spot.close ();
});
