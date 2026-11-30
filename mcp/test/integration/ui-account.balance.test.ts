import { test } from 'node:test';
import assert from 'node:assert/strict';
import { AccountExchange } from '../helpers/fake-ccxt.js';
import { assertNoInfo, callRaw, callsTo, connectAccount as connect } from '../helpers/ui-client.js';

// The account views, over a real client <-> server pair (see test/helpers/ui-client.ts). Same
// contract as the market views (ui.*.test.ts): a compact summary for the model, the dataset
// for the view — and only for a host that renders it. This file: show_balance.

test ('show_balance: valued holdings for the view, totals and the largest rows for the model', async () => {
    const client = await connect ();
    const { result, envelope, structured } = await callRaw (client, 'show_balance', { 'account': 'main' });
    assert.equal (result.isError, undefined);
    assert.equal (envelope.ok, true);
    const rows = [
        // value desc, then total desc (USDT 1000 before SOL 10 at the same value), then the
        // rows that could not be priced, largest total first, the one without a total last
        { 'code': 'BTC', 'free': 0.4, 'used': 0.1, 'total': 0.5, 'price': 50000, 'value': 25000 },
        { 'code': 'USDT', 'free': 900, 'used': 100, 'total': 1000, 'price': 1, 'value': 1000 },
        { 'code': 'SOL', 'free': 10, 'used': 0, 'total': 10, 'price': 100, 'value': 1000 }, // priced from bid/ask
        { 'code': 'DOGE', 'free': 5000, 'total': 5000 }, // its only market is inactive; used not reported
        { 'code': 'XRP', 'free': 300, 'used': 0, 'total': 300 }, // only a USD market — never mixed into a USDT total
        // the venue did not report a total: it is neither made up from free + used nor valued
        { 'code': 'ETH', 'free': 1.5, 'used': 0.5 },
    ];
    assert.deepEqual (structured, {
        'view': 'balance',
        'ui': 'displayed',
        'exchange': 'fakex',
        'exchangeName': 'Fakex',
        'account': 'main',
        'environment': 'live',
        'timestamp': 1700000000000,
        'datetime': '2023-11-14T22:13:20.000Z',
        'hiddenZeroBalances': 1,
        'summary': {
            'currencies': 6,
            'quote': 'USDT',
            'totalValue': 27000,
            'largest': rows.map (({ price, ...row }) => row),
        },
        'notice': structured.notice,
        'balances': rows,
        'quote': 'USDT',
        'totalValue': 27000,
        'unpricedCurrencies': 3,
    });
    assert.deepEqual (envelope.data, structured.summary);
    assert.equal (envelope.meta.account, 'main');
    assert.equal (envelope.meta.exchange, 'fakex');
    assert.equal (envelope.meta.environment, 'live');
    assert.equal (envelope.meta.hiddenZeroBalances, 1);
    assert.equal (envelope.meta.ui, 'displayed');
    assert.equal (envelope.meta.omitted, undefined);
    assert.match (envelope.meta.notice, /3 of 6 currencies could not be priced in USDT and are not part of totalValue, which is therefore a partial total/);
    assert.match (envelope.meta.notice, /displayed to the user/);
    assert.equal (structured.notice, envelope.meta.notice);
    // the model is told in meta, not only in prose, that the total leaves holdings out
    assert.equal (envelope.meta.totalValuePartial, true);
    assert.equal (envelope.meta.unpricedCurrencies, 3);
    assert.ok (!('valuedAtPar' in envelope.meta));
    // ONE price request for everything, and only for markets against the chosen quote
    assert.deepEqual (callsTo ('fetchTickers'), [ [ 'fetchTickers', [ [ 'SOL/USDT', 'BTC/USDT' ] ] ] ]);
    assertNoInfo (result, 'show_balance');
    await client.close ();
});

test ('show_balance: the summary keeps ten rows and says how many it left out', async () => {
    class Many extends AccountExchange {
        async fetchBalance (params: any = {}): Promise<any> {
            AccountExchange.calls.push ([ 'fetchBalance', [ params ] ]);
            const balance: Record<string, any> = { 'info': {}, 'free': {}, 'used': {}, 'total': {} };
            for (let i = 1; i <= 14; i++) {
                balance['C' + String (i).padStart (2, '0')] = { 'free': i, 'used': 0, 'total': i };
            }
            return balance;
        }
    }
    const client = await connect ({ 'exchangeClass': Many });
    const { envelope, structured } = await callRaw (client, 'show_balance', { 'account': 'main' });
    assert.equal (envelope.data.currencies, 14);
    assert.equal (envelope.data.largest.length, 10);
    assert.equal (envelope.data.largest[0].code, 'C14', 'largest total first when nothing is valued');
    assert.equal (envelope.meta.omitted, 4);
    assert.equal (structured.balances.length, 14);
    // no timestamp from the venue: none is made up
    assert.ok (!('timestamp' in structured) && !('timestamp' in envelope.meta));
    await client.close ();
});

test ('show_balance: nonzeroOnly false shows zero rows; marketType and params reach fetchBalance like get_balance', async () => {
    const client = await connect ();
    const { envelope, structured } = await callRaw (client, 'show_balance', { 'account': 'main', 'nonzeroOnly': false, 'marketType': 'swap', 'params': { 'subAccount': 'x' } });
    assert.equal (structured.hiddenZeroBalances, 0);
    assert.deepEqual (structured.balances.find ((row: any) => row.code === 'ZERO'), { 'code': 'ZERO', 'free': 0, 'used': 0, 'total': 0 });
    assert.equal (envelope.data.currencies, 7);
    assert.deepEqual (callsTo ('fetchBalance'), [ [ 'fetchBalance', [ { 'subAccount': 'x', 'type': 'swap' } ] ] ]);
    // a zero balance is neither priced nor counted as unpriced
    assert.equal (envelope.meta.unpricedCurrencies, 3);
    await client.close ();
});

test ('show_balance: the environment of a sandbox / demo account is on the payload and in meta', async () => {
    const client = await connect ();
    for (const [ account, environment ] of [ [ 'paper', 'sandbox' ], [ 'demo', 'demo' ] ]) {
        const { envelope, structured } = await callRaw (client, 'show_balance', { account });
        assert.equal (structured.environment, environment);
        assert.equal (structured.account, account);
        assert.equal (envelope.meta.environment, environment);
    }
    await client.close ();
});

test ('show_balance: an exchange without fetchTickers is not valued — and is not asked ticker by ticker', async () => {
    let tickerCalls = 0;
    class NoTickers extends AccountExchange {
        constructor (config: Record<string, any> = {}) {
            super (config);
            this.has = { ...this.has, 'fetchTickers': false };
        }

        async fetchTicker (symbol: string): Promise<any> {
            tickerCalls += 1;
            return super.fetchTicker (symbol);
        }
    }
    const client = await connect ({ 'exchangeClass': NoTickers });
    const { envelope, structured } = await callRaw (client, 'show_balance', { 'account': 'main' });
    assert.equal (envelope.ok, true);
    assert.equal (tickerCalls, 0);
    assert.deepEqual (callsTo ('fetchTickers'), []);
    assert.ok (!('quote' in structured) && !('totalValue' in structured));
    assert.ok (!('quote' in envelope.data) && !('totalValue' in envelope.data));
    for (const row of structured.balances) {
        assert.ok (!('price' in row) && !('value' in row), row.code);
    }
    // without values the order is total desc, the row without a total last
    assert.deepEqual (structured.balances.map ((row: any) => row.code), [ 'DOGE', 'USDT', 'XRP', 'SOL', 'BTC', 'ETH' ]);
    assert.match (envelope.meta.notice, /holdings are not valued: fakex has no fetchTickers/);
    await client.close ();
});

test ('show_balance: a failing price fetch never fails the tool — rows without values plus a notice', async () => {
    class ThrowingTickers extends AccountExchange {
        async fetchTickers (): Promise<any> {
            throw new Error ('fakex {"code":-1003,"msg":"Too many requests"}');
        }
    }
    const client = await connect ({ 'exchangeClass': ThrowingTickers });
    const { result, envelope, structured } = await callRaw (client, 'show_balance', { 'account': 'main' });
    assert.equal (result.isError, undefined);
    assert.equal (envelope.ok, true);
    assert.equal (structured.balances.length, 6);
    assert.ok (!('quote' in structured) && !('totalValue' in structured));
    assert.ok (structured.balances.every ((row: any) => !('price' in row) && !('value' in row)));
    assert.match (envelope.meta.notice, /holdings are not valued: fetching prices failed \(.*Too many requests/);
    await client.close ();
});

test ('show_balance: no market against a valuation currency and none of them held means no valuation', async () => {
    class Unpriceable extends AccountExchange {
        async fetchBalance (params: any = {}): Promise<any> {
            AccountExchange.calls.push ([ 'fetchBalance', [ params ] ]);
            return { 'info': {}, 'free': {}, 'used': {}, 'total': {}, 'ABC': { 'free': 1, 'used': 0, 'total': 1 }, 'XYZ': { 'free': 2, 'used': 0, 'total': 2 } };
        }
    }
    const client = await connect ({ 'exchangeClass': Unpriceable });
    const { envelope, structured } = await callRaw (client, 'show_balance', { 'account': 'main' });
    assert.equal (envelope.ok, true);
    assert.deepEqual (callsTo ('fetchTickers'), []);
    assert.ok (!('quote' in structured));
    assert.match (envelope.meta.notice, /holdings are not valued: fakex lists no market for them against a currency they could be valued in/);
    await client.close ();
});

test ('show_balance: a USD account on a USD venue is valued in USD — cash, USD-only assets and all', async () => {
    class UsdVenue extends AccountExchange {
        constructor (config: Record<string, any> = {}) {
            super (config);
            this.markets = {
                'BTC/USD': { ...this.markets['BTC/USDT'], 'symbol': 'BTC/USD', 'quote': 'USD' },
                'XRP/USD': this.markets['XRP/USD'],
                'USDT/USD': { ...this.markets['BTC/USDT'], 'symbol': 'USDT/USD', 'base': 'USDT', 'quote': 'USD' },
            };
        }

        async fetchBalance (params: any = {}): Promise<any> {
            AccountExchange.calls.push ([ 'fetchBalance', [ params ] ]);
            return { 'info': {}, 'free': {}, 'used': {}, 'total': {}, 'USD': { 'free': 500, 'used': 0, 'total': 500 }, 'BTC': { 'free': 1, 'used': 0, 'total': 1 }, 'XRP': { 'free': 100, 'used': 0, 'total': 100 }, 'USDT': { 'free': 10, 'used': 0, 'total': 10 } };
        }

        async fetchTickers (symbols: string[]): Promise<any> {
            AccountExchange.calls.push ([ 'fetchTickers', [ symbols ] ]);
            return { 'BTC/USD': { 'last': 60000 }, 'XRP/USD': { 'last': 0.5 }, 'USDT/USD': { 'last': 0.999 } };
        }
    }
    const client = await connect ({ 'exchangeClass': UsdVenue });
    const { envelope, structured } = await callRaw (client, 'show_balance', { 'account': 'main' });
    assert.equal (structured.quote, 'USD');
    // a listed market between two dollar currencies is used: pegs do break
    assert.deepEqual (structured.balances.map ((row: any) => [ row.code, row.value ]), [ [ 'BTC', 60000 ], [ 'USD', 500 ], [ 'XRP', 50 ], [ 'USDT', 9.99 ] ]);
    assert.equal (envelope.data.totalValue, 60559.99);
    assert.ok (!('totalValuePartial' in envelope.meta) && !('valuedAtPar' in envelope.meta));
    await client.close ();
});

test ('show_balance: dollar currencies without a market between them count 1:1 — and say so', async () => {
    class ParVenue extends AccountExchange {
        async fetchBalance (params: any = {}): Promise<any> {
            AccountExchange.calls.push ([ 'fetchBalance', [ params ] ]);
            return { 'info': {}, 'free': {}, 'used': {}, 'total': {}, 'USDT': { 'free': 100, 'used': 0, 'total': 100 }, 'FDUSD': { 'free': 20, 'used': 0, 'total': 20 } };
        }
    }
    const client = await connect ({ 'exchangeClass': ParVenue });
    const { envelope, structured } = await callRaw (client, 'show_balance', { 'account': 'main' });
    assert.equal (structured.quote, 'USDT');
    assert.deepEqual (structured.valuedAtPar, [ 'FDUSD' ]);
    assert.deepEqual (structured.balances.find ((row: any) => row.code === 'FDUSD'), { 'code': 'FDUSD', 'free': 20, 'used': 0, 'total': 20, 'price': 1, 'value': 20, 'par': true });
    assert.deepEqual (envelope.meta.valuedAtPar, [ 'FDUSD' ]);
    assert.match (envelope.meta.notice, /FDUSD is counted 1:1 with USDT: fakex lists no market between them.*an assumption, not a market price/);
    // a held quote and a par holding need no price request at all
    assert.deepEqual (callsTo ('fetchTickers'), []);
    await client.close ();
});

test ('show_balance: a ticker price of zero is not a valuation — the holding is reported as unpriced', async () => {
    class ZeroPrice extends AccountExchange {
        async fetchTickers (symbols: string[]): Promise<any> {
            AccountExchange.calls.push ([ 'fetchTickers', [ symbols ] ]);
            return { 'BTC/USDT': { 'last': 0, 'close': 0 }, 'SOL/USDT': { 'last': 100 } };
        }
    }
    const client = await connect ({ 'exchangeClass': ZeroPrice });
    const { envelope, structured } = await callRaw (client, 'show_balance', { 'account': 'main' });
    const btc = structured.balances.find ((row: any) => row.code === 'BTC');
    assert.ok (!('price' in btc) && !('value' in btc));
    assert.equal (envelope.meta.unpricedCurrencies, 4);
    assert.equal (structured.totalValue, 2000);
    await client.close ();
});

test ('show_balance: a large account is priced whole from one call — the valuable holding is not cut for its small unit amount', async () => {
    class Large extends AccountExchange {
        constructor (config: Record<string, any> = {}) {
            super (config);
            for (let i = 0; i < 45; i++) {
                const code = 'D' + String (i).padStart (2, '0');
                this.markets[code + '/USDT'] = { ...this.markets['ETH/USDT'], 'symbol': code + '/USDT', 'base': code };
            }
        }

        async fetchBalance (params: any = {}): Promise<any> {
            AccountExchange.calls.push ([ 'fetchBalance', [ params ] ]);
            const balance: Record<string, any> = { 'info': {}, 'free': {}, 'used': {}, 'total': {}, 'BTC': { 'free': 0.5, 'used': 0, 'total': 0.5 } };
            for (let i = 0; i < 45; i++) {
                balance['D' + String (i).padStart (2, '0')] = { 'free': 1000, 'used': 0, 'total': 1000 };
            }
            return balance;
        }

        async fetchTickers (symbols?: string[], params: any = {}): Promise<any> {
            AccountExchange.calls.push ([ 'fetchTickers', [ symbols, params ] ]);
            const board: Record<string, any> = { 'BTC/USDT': { 'last': 50000 } };
            for (let i = 0; i < 45; i++) {
                board['D' + String (i).padStart (2, '0') + '/USDT'] = { 'last': 0.001 };
            }
            return board;
        }
    }
    const client = await connect ({ 'exchangeClass': Large });
    const { envelope, structured } = await callRaw (client, 'show_balance', { 'account': 'main' });
    // past 40 markets the whole board is fetched, in one call without a symbol list
    assert.deepEqual (callsTo ('fetchTickers'), [ [ 'fetchTickers', [ undefined, {} ] ] ]);
    assert.equal (structured.balances[0].code, 'BTC');
    assert.equal (structured.balances[0].value, 25000);
    assert.equal (envelope.meta.unpricedCurrencies, undefined);
    assert.equal (envelope.data.largest.length, 10);
    assert.equal (envelope.meta.omitted, 36);
    await client.close ();
});

test ('get_balance and show_balance read the same rows from the same call', async () => {
    const client = await connect ();
    const { envelope: data } = await callRaw (client, 'get_balance', { 'account': 'main', 'nonzeroOnly': false });
    const { structured } = await callRaw (client, 'show_balance', { 'account': 'main', 'nonzeroOnly': false });
    assert.deepEqual (structured.balances.map ((row: any) => row.code).sort (), Object.keys (data.data).sort ());
    for (const row of structured.balances) {
        for (const field of [ 'free', 'used', 'total' ]) {
            // a field get_balance has as undefined (absent in JSON) or null is absent in the view
            assert.equal (row[field], data.data[row.code][field] ?? undefined, row.code + '.' + field);
        }
    }
    assert.deepEqual (callsTo ('fetchBalance').map ((call) => call[1]), [ [ {} ], [ {} ] ]);
    await client.close ();
});
