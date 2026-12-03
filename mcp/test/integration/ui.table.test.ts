import { test } from 'node:test';
import assert from 'node:assert/strict';
import { FakeExchange } from '../helpers/fake-ccxt.js';
import { callRaw, connect, connectUi, T0 } from '../helpers/ui-client.js';

// MCP Apps end to end, against a real client <-> server pair on the fake ccxt (see
// test/helpers/ui-client.ts). show_table: the generic table of list-shaped public data.

const SWAP = 'BTC/USDT:USDT';

test ('show_table: funding rate history is a newest-first table, and the model gets the latest rows', async () => {
    const client = await connectUi ();
    const { result, envelope, structured } = await callRaw (client, 'show_table', { 'exchange': 'fakex', 'data': 'funding_rate_history', 'symbols': [ SWAP ], 'since': T0, 'limit': 30 });
    assert.notEqual (result.isError, true);
    assert.equal (structured.view, 'table');
    assert.equal (structured.ui, 'displayed');
    assert.equal (structured.title, 'Funding rate history');
    assert.deepEqual (structured.symbols, [ SWAP ]);
    assert.deepEqual (structured.columns, [ { 'key': 'timestamp', 'label': 'Time', 'kind': 'time' }, { 'key': 'fundingRate', 'label': 'Funding rate', 'kind': 'rate' } ]);
    assert.equal (structured.rows.length, 30);
    assert.deepEqual (structured.rows[0], [ T0 + 29 * 28800000, -0.00005 ]);
    assert.deepEqual (structured.rows[29], [ T0, 0.0001 ]);
    assert.equal (envelope.ok, true);
    assert.equal (envelope.meta.ui, 'displayed');
    assert.equal (envelope.data.count, 30);
    assert.equal (envelope.data.rows.length, 10, 'the summary carries the ten most recent rows');
    assert.deepEqual (envelope.data.rows[0], { 'datetime': new Date (T0 + 29 * 28800000).toISOString (), 'fundingRate': -0.00005 });
    assert.equal (envelope.data.from, new Date (T0).toISOString ());
    assert.deepEqual (structured.summary, envelope.data);
    assert.ok (!JSON.stringify (structured).includes ('raw'), 'the exchange info payload never reaches the view');
    await client.close ();
});

test ('show_table: every dataset answers, with the columns the exchange has values for', async () => {
    const client = await connectUi ();
    const cases: [ string, string[], string[] ][] = [
        [ 'trades', [ 'BTC/USDT' ], [ 'timestamp', 'side', 'price', 'amount', 'cost' ] ],
        // the fake's funding time is in the past: no next funding to count down to
        [ 'funding_rates', [ SWAP, 'ETH/USDT:USDT' ], [ 'symbol', 'fundingRate', 'annualizedRate', 'interval', 'markPrice', 'indexPrice' ] ],
        [ 'funding_rates', [ SWAP ], [ 'symbol', 'fundingRate' ] ],
        [ 'funding_rate_history', [ SWAP ], [ 'timestamp', 'fundingRate' ] ],
        [ 'open_interest', [ SWAP, 'ETH/USDT:USDT' ], [ 'symbol', 'openInterestAmount', 'openInterestValue', 'timestamp' ] ],
        [ 'open_interest_history', [ SWAP ], [ 'timestamp', 'openInterestAmount', 'openInterestValue' ] ],
    ];
    for (const [ data, symbols, keys ] of cases) {
        const { result, structured } = await callRaw (client, 'show_table', { 'exchange': 'fakex', data, symbols });
        assert.notEqual (result.isError, true, data);
        assert.deepEqual (structured.columns.map ((column: any) => column.key), keys, data);
        assert.ok (structured.rows.length > 0, data);
        for (const row of structured.rows) {
            assert.equal (row.length, keys.length, data);
        }
    }
    const history = await callRaw (client, 'show_table', { 'exchange': 'fakex', 'data': 'open_interest_history', 'symbols': [ SWAP ], 'timeframe': '4h' });
    assert.equal (history.structured.timeframe, '4h');
    assert.equal (history.structured.limit, 50);
    await client.close ();
});

test ('show_table: symbols without data are named, and the limit is clamped and reported', async () => {
    const client = await connectUi ();
    const rates = await callRaw (client, 'show_table', { 'exchange': 'fakex', 'data': 'funding_rates', 'symbols': [ SWAP, 'NOPE/USDT:USDT', SWAP ] });
    assert.deepEqual (rates.structured.symbols, [ SWAP, 'NOPE/USDT:USDT' ]);
    assert.deepEqual (rates.structured.missing, [ 'NOPE/USDT:USDT' ]);
    assert.deepEqual (rates.envelope.meta.missing, [ 'NOPE/USDT:USDT' ]);
    assert.match (rates.envelope.meta.notice, /no data was returned for: NOPE\/USDT:USDT/);
    assert.equal (rates.structured.rows.length, 1);
    const clamped = await callRaw (client, 'show_table', { 'exchange': 'fakex', 'data': 'funding_rate_history', 'symbols': [ SWAP ], 'limit': 5000 });
    assert.deepEqual (clamped.envelope.meta.limitClamped, { 'requested': 5000, 'applied': 200 });
    assert.equal (clamped.structured.rows.length, 200);
    await client.close ();
});

test ('show_table: bad requests are plain errors that never reach the exchange', async () => {
    const client = await connectUi ();
    const code = async (args: any): Promise<string> => {
        const result: any = await client.callTool ({ 'name': 'show_table', 'arguments': { 'exchange': 'fakex', ...args } });
        assert.equal (result.isError, true, JSON.stringify (args));
        assert.equal (result.structuredContent, undefined);
        return JSON.parse (result.content[0].text).error?.code;
    };
    assert.equal (await code ({ 'data': 'trades', 'symbols': [ 'BTC/USDT', 'ETH/USDT' ] }), 'BAD_REQUEST');
    assert.equal (await code ({ 'data': 'open_interest_history', 'symbols': [ SWAP ], 'timeframe': '../1h' }), 'BAD_TIMEFRAME');
    for (const args of [ { 'data': 'fetchBalance', 'symbols': [ SWAP ] }, { 'data': 'trades', 'symbols': [] }, { 'data': 'trades' }, { 'data': 'funding_rates', 'symbols': Array.from ({ 'length': 21 }, (_, i) => 'S' + i + '/USDT:USDT') } ]) {
        const result: any = await client.callTool ({ 'name': 'show_table', 'arguments': { 'exchange': 'fakex', ...args } }).catch ((error: any) => ({ 'isError': true, 'thrown': error }));
        assert.equal (result.isError, true, JSON.stringify (args));
    }
    await client.close ();
});

test ('show_table: a host without MCP Apps gets the summary only', async () => {
    const client = await connect ();
    const { envelope, structured } = await callRaw (client, 'show_table', { 'exchange': 'fakex', 'data': 'funding_rate_history', 'symbols': [ SWAP ] });
    assert.equal (structured.ui, 'unsupported');
    assert.equal (structured.rows, undefined);
    assert.equal (structured.columns, undefined);
    assert.equal (structured.summary.rows.length, 10);
    assert.match (envelope.meta.notice, /the summary holds the most recent rows/);
    const trades = await callRaw (client, 'show_table', { 'exchange': 'fakex', 'data': 'trades', 'symbols': [ 'BTC/USDT' ] });
    assert.match (trades.envelope.meta.notice, /get_trades returns the full dataset/);
    await client.close ();
});

// funding rates as venues report them: the upcoming settlement in fundingTimestamp (and the one
// after it in nextFundingTimestamp, okx-style), an interval or none
class FundingExchange extends FakeExchange {
    async fetchFundingRates (symbols: string[]): Promise<any> {
        const ahead = Date.now () + 3 * 3600000;
        const rates: Record<string, any> = {
            'BTC/USDT:USDT': { 'fundingRate': 0.0001, 'interval': '8h', 'fundingTimestamp': ahead, 'nextFundingTimestamp': ahead + 28800000, 'nextFundingRate': 0.00012, 'markPrice': 50000.123456789, 'indexPrice': 49990 },
            'ETH/USDT:USDT': { 'fundingRate': -0.0003, 'interval': '1h', 'nextFundingTimestamp': ahead - 7200000, 'markPrice': 2500 },
            'SOL/USDT:USDT': { 'fundingRate': 0.0005, 'markPrice': 150 },
        };
        const result: Record<string, any> = {};
        for (const symbol of symbols) {
            if (rates[symbol] !== undefined) {
                result[symbol] = { symbol, ...rates[symbol], 'info': { 'raw': true } };
            }
        }
        return result;
    }
}

test ('show_table funding_rates: annualised from the reported interval only, the next funding ahead, and the extremes for the model', async () => {
    const client = await connectUi ({ 'exchangeClass': FundingExchange });
    const symbols = [ SWAP, 'ETH/USDT:USDT', 'SOL/USDT:USDT' ];
    const { envelope, structured } = await callRaw (client, 'show_table', { 'exchange': 'fakex', 'data': 'funding_rates', symbols });
    assert.deepEqual (structured.columns, [
        { 'key': 'symbol', 'label': 'Symbol', 'kind': 'text' },
        { 'key': 'fundingRate', 'label': 'Funding rate', 'kind': 'rate' },
        { 'key': 'annualizedRate', 'label': 'Annualised', 'kind': 'rate' },
        { 'key': 'interval', 'label': 'Interval', 'kind': 'text' },
        { 'key': 'nextFundingTime', 'label': 'Next funding', 'kind': 'countdown' },
        { 'key': 'nextFundingRate', 'label': 'Next rate', 'kind': 'rate' },
        { 'key': 'markPrice', 'label': 'Mark price', 'kind': 'price' },
        { 'key': 'indexPrice', 'label': 'Index price', 'kind': 'price' },
    ]);
    const [ btc, eth, sol ] = structured.rows;
    assert.equal (btc[2], 0.1095, '0.01 % three times a day');
    assert.equal (eth[2], -2.628, '−0.03 % every hour');
    assert.equal (sol[2], null, 'no interval reported: no annualised rate (never an assumed 8h)');
    assert.equal (sol[3], null);
    assert.ok (btc[4] > Date.now (), 'the upcoming settlement');
    assert.ok (eth[4] > Date.now (), 'ETH reported its next one as nextFundingTimestamp only');
    assert.equal (sol[4], null);
    assert.equal (btc[6], 50000.12346, 'prices keep ten significant digits');
    assert.equal (envelope.data.highest, 0.0005);
    assert.equal (envelope.data.highestSymbol, 'SOL/USDT:USDT');
    assert.equal (envelope.data.lowest, -0.0003);
    assert.equal (envelope.data.lowestSymbol, 'ETH/USDT:USDT');
    assert.equal (envelope.data.median, 0.0001);
    assert.match (envelope.data.rows[0].nextFundingTime, /^\d{4}-\d\d-\d\dT/);
    assert.equal (envelope.data.rows[0].annualizedRate, 0.1095);
    await client.close ();
});

test ('show_table trades: units for the amount and cost columns, cost as money, and the tape figures for the model', async () => {
    const client = await connectUi ();
    const { envelope, structured } = await callRaw (client, 'show_table', { 'exchange': 'fakex', 'data': 'trades', 'symbols': [ 'BTC/USDT' ], 'limit': 20 });
    assert.equal (structured.base, 'BTC');
    assert.equal (structured.quote, 'USDT');
    assert.equal (structured.amountUnit, 'BTC');
    assert.equal (structured.contractSize, 1);
    assert.equal (structured.inverse, false);
    assert.equal (structured.columns.find ((column: any) => column.key === 'cost').kind, 'value');
    // the fake's 20 trades: all buys of 0.01 at 50000, in one millisecond
    assert.equal (envelope.data.count, 20);
    assert.equal (envelope.data.last, 50000);
    assert.equal (envelope.data.lastSide, 'buy');
    assert.equal (envelope.data.vwap, 50000);
    assert.equal (envelope.data.buys, 20);
    assert.equal (envelope.data.sells, 0);
    assert.equal (envelope.data.buyVolume, 0.2);
    assert.equal (envelope.data.buyVolumePercent, 100);
    assert.equal (envelope.data.volumeUnit, 'BTC');
    assert.equal (envelope.data.spanSeconds, 0);
    assert.equal (envelope.data.rows.length, 10);
    // the other datasets carry no trade figures and no units
    const interest = await callRaw (client, 'show_table', { 'exchange': 'fakex', 'data': 'open_interest', 'symbols': [ SWAP ] });
    assert.equal (interest.structured.base, undefined);
    assert.equal (interest.envelope.data.vwap, undefined);
    assert.equal (interest.structured.columns.find ((column: any) => column.key === 'openInterestValue').kind, 'value');
    await client.close ();
});
