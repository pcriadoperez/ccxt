// The canned payloads of the view preview (scripts/preview-ui.mjs), in a module of their own so
// the DOM tests (test/unit/dom.*.test.ts) render the very same data: what show_chart /
// show_orderbook / show_tickers / show_table (ts/tools/ui.ts) and show_balance / show_orders /
// show_positions (ts/tools/ui-account.ts) put in structuredContent when a view is displayed.
// test/unit/ui.test.ts validates every one against the tools' outputSchema, so
// they cannot drift from the real shapes. Every amount here is made up.

// deterministic pseudo-random walk so screenshots are stable between runs
export function makeCandles (count, stepMs, start, seed) {
    let state = seed;
    const random = () => {
        state = (state * 1664525 + 1013904223) % 4294967296;
        return state / 4294967296;
    };
    const candles = [];
    let price = start;
    const end = Date.UTC (2026, 10, 23, 12, 0, 0);
    for (let i = 0; i < count; i++) {
        const open = price;
        const close = open * (1 + (random () - 0.48) * 0.012);
        const high = Math.max (open, close) * (1 + random () * 0.004);
        const low = Math.min (open, close) * (1 - random () * 0.004);
        candles.push ([ end - (count - 1 - i) * stepMs, round (open), round (high), round (low), round (close), round (40 + random () * 400) ]);
        price = close;
    }
    return candles;
}

export function round (value) {
    return Number (value.toPrecision (7));
}

export const STEP = { '1m': 60000, '5m': 300000, '15m': 900000, '1h': 3600000, '4h': 14400000, '1d': 86400000, '1w': 604800000 };

export const NOW = Date.UTC (2026, 10, 23, 12, 0, 0);

export const plain = (value) => JSON.parse (JSON.stringify (value));

// the summary the server computes from the candles (summarizeCandles in ts/tools/ui.ts)
function candleSummary (candles) {
    const first = candles[0];
    const last = candles[candles.length - 1];
    return {
        'count': candles.length,
        'from': new Date (first[0]).toISOString (),
        'to': new Date (last[0]).toISOString (),
        'open': first[1],
        'close': last[4],
        'changePercent': Number ((((last[4] - first[1]) / first[1]) * 100).toFixed (4)),
        'high': Math.max (...candles.map ((candle) => candle[2])),
        'low': Math.min (...candles.map ((candle) => candle[3])),
        'volume': Number (candles.reduce ((sum, candle) => sum + candle[5], 0).toPrecision (12)),
    };
}

export function chartPayload (timeframe = '1h', limit = 200) {
    const candles = makeCandles (limit, STEP[timeframe] ?? STEP['1h'], 94000, 7 + limit + (STEP[timeframe] ?? 1) % 97);
    return {
        'view': 'chart',
        'ui': 'displayed',
        'exchange': 'binance',
        'exchangeName': 'Binance',
        'symbol': 'BTC/USDT',
        timeframe,
        limit,
        'summary': candleSummary (candles),
        'timeframes': Object.keys (STEP),
        candles,
    };
}

export function bookPayload (limit = 50) {
    const mid = 94250;
    const side = (direction) => Array.from ({ 'length': limit }, (_, i) => [ round (mid + direction * (0.5 + i * 1.5 + (i % 3) * 0.4)), round (0.05 + ((i * 37) % 11) * 0.21 + (i % 7 === 0 ? 2.4 : 0)) ]);
    const bids = side (-1);
    const asks = side (1);
    const depth = (levels) => Number (levels.reduce ((sum, level) => sum + level[1], 0).toPrecision (12));
    return {
        'view': 'orderbook',
        'ui': 'displayed',
        'exchange': 'binance',
        'exchangeName': 'Binance',
        'symbol': 'BTC/USDT',
        'base': 'BTC',
        'quote': 'USDT',
        // a spot book: amounts are base currency (a contract market sends its contractSize,
        // inverse flag and 'amountUnit': 'contracts' here)
        'contractSize': 1,
        'inverse': false,
        'amountUnit': 'BTC',
        limit,
        'timestamp': Date.UTC (2026, 10, 23, 12, 0, 0),
        'datetime': '2026-11-23T12:00:00.000Z',
        'summary': {
            'bestBid': bids[0][0],
            'bestAsk': asks[0][0],
            'bidLevels': bids.length,
            'askLevels': asks.length,
            'bidDepth': depth (bids),
            'askDepth': depth (asks),
            'depthUnit': 'BTC',
            'mid': (bids[0][0] + asks[0][0]) / 2,
            'spread': Number ((asks[0][0] - bids[0][0]).toFixed (8)),
            'spreadPercent': Number ((((asks[0][0] - bids[0][0]) / ((bids[0][0] + asks[0][0]) / 2)) * 100).toPrecision (3)),
        },
        bids,
        asks,
    };
}

export function tickersPayload () {
    const rows = [
        [ 'BTC/USDT', 94250.12, 2.31, 95100, 91800, 18234.5, 1712345678 ],
        [ 'ETH/USDT', 3312.45, -1.12, 3390, 3270, 254321.1, 842345678 ],
        [ 'SOL/USDT', 187.33, 5.87, 189.9, 175.2, 3254321, 602345678 ],
        [ 'XRP/USDT', 0.6123, -0.42, 0.622, 0.604, 812345678, 497345678 ],
        [ 'DOGE/USDT', 0.08412, 0, 0.0851, 0.0832, 2912345678, 244345678 ],
        [ 'PEPE/USDT', 0.00001234, -7.9, 0.0000135, 0.0000121, 9812345678901, 121345678 ],
        [ 'NEW/USDT', 1.02, undefined, undefined, undefined, undefined, undefined ],
    ];
    const tickers = rows.map (([ symbol, last, percentage, high, low, baseVolume, quoteVolume ]) => JSON.parse (JSON.stringify ({
            symbol, last, percentage, high, low, baseVolume, quoteVolume,
            'bid': last * 0.9999, 'ask': last * 1.0001,
            'timestamp': Date.UTC (2026, 10, 23, 12, 0, 0), 'datetime': '2026-11-23T12:00:00.000Z',
        })));
    return {
        'view': 'tickers',
        'ui': 'displayed',
        'exchange': 'binance',
        'exchangeName': 'Binance',
        'symbols': rows.map ((row) => row[0]),
        'summary': tickers.map (({ symbol, last, percentage, quoteVolume }) => plain ({ symbol, last, percentage, quoteVolume })),
        tickers,
    };
}

// funding-rate history as show_table sends it: columns, then one array per row, newest first
export function tablePayload () {
    const end = Date.UTC (2026, 10, 23, 8, 0, 0);
    const rates = [ 0.0001, 0.000059, -0.000021, 0.000083, 0.0001, 0, 0.000127, -0.000064, 0.000045, 0.0001, 0.000031, 0.000072 ];
    const rows = rates.map ((rate, index) => [ end - index * 28800000, rate ]);
    return {
        'view': 'table',
        'ui': 'displayed',
        'exchange': 'binance',
        'exchangeName': 'Binance',
        'data': 'funding_rate_history',
        'title': 'Funding rate history',
        'symbols': [ 'BTC/USDT:USDT' ],
        'limit': 50,
        'summary': {
            'count': rows.length,
            'from': new Date (rows[rows.length - 1][0]).toISOString (),
            'to': new Date (rows[0][0]).toISOString (),
            'rows': rows.slice (0, 10).map (([ timestamp, fundingRate ]) => ({ 'datetime': new Date (timestamp).toISOString (), fundingRate })),
        },
        'columns': [ { 'key': 'timestamp', 'label': 'Time', 'kind': 'time' }, { 'key': 'fundingRate', 'label': 'Funding rate', 'kind': 'rate' } ],
        rows,
    };
}

// recent trades as show_table sends them (data "trades"): newest first, prices and amounts as
// a busy BTC/USDT tape has them, several trades in one second, with the tape's figures
export function tradesTablePayload (count = 60) {
    const end = Date.UTC (2026, 10, 23, 12, 0, 0);
    let state = 41;
    const random = () => {
        state = (state * 1664525 + 1013904223) % 4294967296;
        return state / 4294967296;
    };
    const rows = [];
    let time = end;
    let price = 94250.12;
    for (let i = 0; i < count; i++) {
        const side = (random () < 0.56) ? 'buy' : 'sell';
        const amount = Number ((0.0005 + random () * random () * 0.8).toFixed (5));
        rows.push ([ time, side, price, amount, Number ((price * amount).toPrecision (10)) ]);
        time -= Math.floor (random () * 900);
        price = Number ((price + (random () - 0.5) * 3).toFixed (2));
    }
    return {
        'view': 'table',
        'ui': 'displayed',
        'exchange': 'binance',
        'exchangeName': 'Binance',
        'data': 'trades',
        'title': 'Recent trades',
        'symbols': [ 'BTC/USDT' ],
        'limit': count,
        'base': 'BTC',
        'quote': 'USDT',
        'amountUnit': 'BTC',
        'contractSize': 1,
        'inverse': false,
        'summary': plain ({
            'count': rows.length,
            'from': new Date (rows[rows.length - 1][0]).toISOString (),
            'to': new Date (rows[0][0]).toISOString (),
            'last': rows[0][2],
            'lastSide': rows[0][1],
            'rows': rows.slice (0, 10).map (([ timestamp, side, price, amount ]) => ({ 'datetime': new Date (timestamp).toISOString (), side, price, amount })),
        }),
        'columns': [ { 'key': 'timestamp', 'label': 'Time', 'kind': 'time' }, { 'key': 'side', 'label': 'Side', 'kind': 'side' }, { 'key': 'price', 'label': 'Price', 'kind': 'price' }, { 'key': 'amount', 'label': 'Amount', 'kind': 'number' }, { 'key': 'cost', 'label': 'Cost', 'kind': 'value' } ],
        rows,
    };
}

// current funding rates as show_table sends them (data "funding_rates"): an annualised rate
// where the venue reported the interval, the next funding a few hours after `now`
export function fundingTablePayload (now = NOW) {
    const next = now + 3 * 3600000 + 12 * 60000;
    const rows = [
        [ 'BTC/USDT:USDT', 0.0001, 0.1095, '8h', next, 0.000082, 94261.3, 94250.12 ],
        [ 'ETH/USDT:USDT', 0.000059, 0.064605, '8h', next, 0.00007, 3313.02, 3312.45 ],
        [ 'SOL/USDT:USDT', -0.000213, -0.233235, '8h', next, -0.00018, 187.31, 187.33 ],
        [ 'XRP/USDT:USDT', 0.000312, 0.34164, '8h', next, null, 0.6125, 0.6123 ],
        [ 'DOGE/USDT:USDT', 0, 0, '4h', now + 72 * 60000, 0.00001, 0.08413, 0.08412 ],
        [ 'PEPE/USDT:USDT', -0.000751, -6.57876, '1h', now + 12 * 60000, null, 0.00001233, 0.00001234 ],
        [ 'NEW/USDT:USDT', 0.0005, null, null, null, null, 1.02, null ],
    ];
    const rated = rows.map ((row) => row[1]).sort ((a, b) => a - b);
    return {
        'view': 'table',
        'ui': 'displayed',
        'exchange': 'binance',
        'exchangeName': 'Binance',
        'data': 'funding_rates',
        'title': 'Funding rates',
        'symbols': rows.map ((row) => row[0]),
        'summary': {
            'count': rows.length,
            'highest': 0.0005,
            'highestSymbol': 'NEW/USDT:USDT',
            'lowest': -0.000751,
            'lowestSymbol': 'PEPE/USDT:USDT',
            'median': rated[3],
            'rows': rows.map (([ symbol, fundingRate ]) => ({ symbol, fundingRate })),
        },
        'columns': [
            { 'key': 'symbol', 'label': 'Symbol', 'kind': 'text' },
            { 'key': 'fundingRate', 'label': 'Funding rate', 'kind': 'rate' },
            { 'key': 'annualizedRate', 'label': 'Annualised', 'kind': 'rate' },
            { 'key': 'interval', 'label': 'Interval', 'kind': 'text' },
            { 'key': 'nextFundingTime', 'label': 'Next funding', 'kind': 'countdown' },
            { 'key': 'nextFundingRate', 'label': 'Next rate', 'kind': 'rate' },
            { 'key': 'markPrice', 'label': 'Mark price', 'kind': 'price' },
            { 'key': 'indexPrice', 'label': 'Index price', 'kind': 'price' },
        ],
        rows,
    };
}

// ---- the account views (show_balance / show_orders / show_positions, ts/tools/ui-account.ts)
// Made-up accounts: "main" (live) and "testnet" (sandbox). Every amount here is invented.

export const NOW_ISO = '2026-11-23T12:00:00.000Z';
const iso = (ms) => new Date (ms).toISOString ();
const pick = (row, fields) => plain (Object.fromEntries (fields.map ((field) => [ field, row[field] ])));

function accountBase (environment) {
    const live = environment === 'live';
    return {
        'ui': 'displayed',
        'exchange': live ? 'binance' : 'bybit',
        'exchangeName': live ? 'Binance' : 'Bybit',
        'account': live ? 'main' : 'testnet',
        environment,
    };
}

export function balancePayload (environment = 'live') {
    if (environment !== 'live') {
        // a testnet account on an exchange without fetchTickers: no valuation at all, and no
        // timestamp — rows in the server's fallback order (total desc)
        const balances = [
            { 'code': 'USDT', 'free': 100000, 'used': 0, 'total': 100000 },
            { 'code': 'BTC', 'free': 1, 'used': 0, 'total': 1 },
            { 'code': 'ETH', 'free': 0.5, 'used': 0.5, 'total': 1 },
            // free not reported by the venue: shown as missing
            { 'code': 'USDC', 'used': 0, 'total': 0 },
        ];
        return plain ({
            'view': 'balance',
            ...accountBase (environment),
            'hiddenZeroBalances': 0,
            'summary': { 'currencies': balances.length, 'largest': balances.map ((row) => pick (row, [ 'code', 'free', 'used', 'total', 'value' ])) },
            'notice': 'holdings are not valued: bybit has no fetchTickers',
            balances,
        });
    }
    const rows = [
        // [ code, free, used, total, price, par ]
        [ 'BTC', 0.4125, 0.03, 0.4425, 94250.12 ],
        [ 'USDT', 12840.55, 2784, 15624.55, 1 ],
        // a dollar currency with no market against the quote here: counted 1:1 and flagged
        [ 'USD', 1200, 0, 1200, 1, true ],
        [ 'ETH', 3.2, 0, 3.2, 3312.45 ],
        [ 'SOL', 41.7, 12, 53.7, 187.33 ],
        [ 'PEPE', 1250000000, 0, 1250000000, 0.00001234 ],
        [ 'DOGE', 1500.5, 0, 1500.5, 0.08412 ],
        // held but not valued: no market against the quote currency, or the ticker had no price
        [ '1000000MOGCOINLONGNAME', 7300000.123456, 0, 7300000.123456, undefined ],
        [ 'LDBNB', 0.00004213, 0, 0.00004213, undefined ],
        // free/used not reported — some venues report a total only
        [ 'XRP', undefined, undefined, 250, 0.6123 ],
    ];
    const balances = rows.map (([ code, free, used, total, price, par ]) => plain ({
        code, free, used, total, price,
        'value': (price === undefined) ? undefined : Number ((total * price).toPrecision (12)),
        par,
    })).sort ((a, b) => (b.value ?? -1) - (a.value ?? -1) || b.total - a.total);
    const totalValue = Number (balances.reduce ((sum, row) => sum + (row.value ?? 0), 0).toPrecision (12));
    const unpriced = balances.filter ((row) => row.value === undefined).length;
    return plain ({
        'view': 'balance',
        ...accountBase (environment),
        'timestamp': NOW,
        'datetime': NOW_ISO,
        'hiddenZeroBalances': 412,
        'summary': { 'currencies': balances.length, 'quote': 'USDT', totalValue, 'largest': balances.slice (0, 10).map ((row) => pick (row, [ 'code', 'free', 'used', 'total', 'value' ])) },
        'notice': unpriced + ' of ' + balances.length + ' currencies could not be priced in USDT and are not part of totalValue, which is therefore a partial total; USD is counted 1:1 with USDT',
        balances,
        'quote': 'USDT',
        totalValue,
        // a partial total: two holdings could not be priced
        'unpricedCurrencies': unpriced,
        'valuedAtPar': balances.filter ((row) => row.par).map ((row) => row.code),
    });
}

// every field of ORDER_FIELDS (ts/format.ts) that a venue would realistically fill in
export function order (id, ageMinutes, symbol, type, side, price, amount, filled, status, extra = {}) {
    const timestamp = NOW - ageMinutes * 60000;
    const average = (filled > 0) ? (extra.average ?? price) : undefined;
    return plain ({
        id,
        'clientOrderId': extra.clientOrderId,
        timestamp,
        'datetime': iso (timestamp),
        'lastTradeTimestamp': (filled > 0) ? timestamp + 42000 : undefined,
        symbol, type, side, price,
        'triggerPrice': extra.triggerPrice,
        'stopLossPrice': extra.stopLossPrice,
        amount,
        'cost': (average !== undefined) ? Number ((filled * average).toPrecision (10)) : 0,
        filled,
        'remaining': (amount !== undefined) ? Number ((amount - filled).toPrecision (10)) : undefined,
        average, status,
        'timeInForce': extra.timeInForce ?? ((type === 'limit') ? 'GTC' : 'IOC'),
        'postOnly': extra.postOnly ?? false,
        'reduceOnly': extra.reduceOnly,
        'fee': extra.fee,
    });
}

export const ORDERS = [
    order ('48211931890', 3, 'BTC/USDT', 'limit', 'sell', 120000, 0.05, 0, 'open', { 'clientOrderId': 'ccxt-mcp-7f3a91', 'postOnly': true }),
    order ('48211931156', 18, 'BTC/USDT', 'limit', 'sell', 96400, 0.02, 0, 'open'),
    order ('48211930412', 95, 'BTC/USDT', 'limit', 'buy', 90500, 0.03, 0.01, 'open', { 'fee': { 'cost': 0.00001, 'currency': 'BTC' } }),
    // a stop order has no limit price, only a trigger
    order ('7719004411', 240, 'ETH/USDT:USDT', 'market', 'sell', undefined, 1.5, 0, 'open', { 'triggerPrice': 3050, 'stopLossPrice': 3050, 'reduceOnly': true }),
    order ('9f1c2e7a-55d0-4b6e-9a31-0c5d8e2f7b44', 1500, '1000000MOGCOINLONGNAME/USDT:USDT', 'limit', 'buy', 0.00000123, 81000000, 0, 'open'),
    // a filled market order: price is absent, the fill is in average/cost
    order ('48211800321', 2900, 'SOL/USDT', 'market', 'buy', undefined, 12, 12, 'closed', { 'average': 184.92, 'fee': { 'cost': 2.21904, 'currency': 'USDT' } }),
    order ('48211700555', 4400, 'ETH/USDT', 'limit', 'sell', 3390, 0.8, 0.8, 'closed', { 'fee': { 'cost': 2.712, 'currency': 'USDT' } }),
    order ('48211600777', 5900, 'DOGE/USDT', 'limit', 'buy', 0.0791, 5000, 0, 'canceled'),
    // sparse row: some venues return almost nothing for old orders
    { 'id': '48211500999', 'symbol': 'XRP/USDT', 'side': 'buy', 'status': 'canceled' },
];

function countBy (rows, field) {
    const counts = {};
    for (const row of rows) {
        if (typeof row[field] === 'string') {
            counts[row[field]] = (counts[row[field]] ?? 0) + 1;
        }
    }
    return counts;
}

export function ordersPayload (environment = 'live', status = 'open', symbol = undefined) {
    const orders = ORDERS.filter ((row) => (status === 'all' || row.status === status) && (symbol === undefined || row.symbol === symbol));
    return plain ({
        'view': 'orders',
        ...accountBase (environment),
        status,
        symbol,
        'limit': 50,
        // a full page, in this made-up example
        'hasMore': status === 'all',
        'summary': {
            'count': orders.length,
            'bySide': countBy (orders, 'side'),
            'byStatus': countBy (orders, 'status'),
            'orders': orders.slice (0, 10).map ((row) => pick (row, [ 'id', 'symbol', 'side', 'type', 'price', 'amount', 'filled', 'status' ])),
        },
        orders,
    });
}

// variant 'mixed': every position reports its PnL, in two settle currencies — the hero shows
// one total per currency
export function positionsPayload (environment = 'live', variant = 'default') {
    const live = environment === 'live';
    // POSITION_FIELDS (ts/format.ts)
    const position = (symbol, side, contracts, contractSize, entryPrice, markPrice, leverage, marginMode, extra = {}) => {
        const notional = Number ((contracts * contractSize * markPrice).toPrecision (10));
        const unrealizedPnl = Number (((markPrice - entryPrice) * contracts * contractSize * ((side === 'long') ? 1 : -1)).toPrecision (8));
        const initialMargin = Number ((notional / leverage).toPrecision (8));
        return {
            symbol, side, contracts, contractSize, notional, entryPrice, markPrice,
            'liquidationPrice': extra.liquidationPrice,
            unrealizedPnl,
            'realizedPnl': extra.realizedPnl,
            'percentage': Number (((unrealizedPnl / initialMargin) * 100).toFixed (2)),
            leverage, marginMode,
            'collateral': initialMargin,
            initialMargin,
            'maintenanceMargin': Number ((notional * 0.005).toPrecision (6)),
            'hedged': false,
            'timestamp': NOW,
            'datetime': NOW_ISO,
        };
    };
    const positions = plain (live ? [
        position ('BTC/USDT:USDT', 'long', 0.25, 1, 91200, 94250.1, 10, 'cross', { 'liquidationPrice': 83410.5, 'realizedPnl': 12.4 }),
        // a losing short
        position ('ETH/USDT:USDT', 'short', 4, 1, 3180, 3312.45, 5, 'isolated', { 'liquidationPrice': 3795.2, 'realizedPnl': -3.15 }),
        // contracts with a contractSize other than 1, and a symbol that will not fit a narrow column
        position ('1000000MOGCOINLONGNAME/USDT:USDT', 'long', 12000, 1000, 0.00000118, 0.00000123, 3, 'isolated'),
        // an inverse dated future, flat PnL, no liquidation price under cross margin
        position ('BTC/USD:BTC-261225', 'short', 15, 100, 94250, 94250, 20, 'cross'),
        // sparse row: only what the venue reported
        { 'symbol': 'SOL/USDT:USDT', 'side': 'long', 'contracts': 30, 'entryPrice': 181.4 },
    ].filter ((row) => variant !== 'mixed' || row.unrealizedPnl !== undefined).map ((row) => ((variant === 'mixed' && row.symbol.startsWith ('BTC/USD:')) ? { ...row, 'unrealizedPnl': -0.0213, 'percentage': -2.84 } : row)) : [
        position ('BTC/USDT:USDT', 'long', 1, 1, 95010, 94250.1, 2, 'cross', { 'liquidationPrice': 48100 }),
    ]);
    // what the server adds (pnlTotals in ts/tools/ui-account.ts): one total per settle
    // currency, without a figure where a position of that currency reports no PnL — the live
    // example mixes USDT with a coin-margined BTC future, and its sparse SOL row silences USDT
    const totals = [];
    for (const row of positions) {
        const currency = /^[^/:]+\/([^/:]+)(?::([^-:]+))?/.exec (row.symbol).slice (1).reverse ().find ((code) => code !== undefined);
        let total = totals.find ((entry) => entry.currency === currency);
        if (total === undefined) {
            total = { currency, 'positions': 0, 'sum': 0, 'known': true };
            totals.push (total);
        }
        total.positions += 1;
        total.known = total.known && row.unrealizedPnl !== undefined;
        total.sum += row.unrealizedPnl ?? 0;
    }
    const pnlTotals = plain (totals.map (({ currency, positions: count, sum, known }) => ({ currency, 'positions': count, 'unrealizedPnl': known ? Number (sum.toPrecision (12)) : undefined })));
    const complete = pnlTotals.filter ((total) => total.unrealizedPnl !== undefined);
    const single = (pnlTotals.length === 1 && complete.length === 1) ? complete[0] : undefined;
    return plain ({
        'view': 'positions',
        ...accountBase (environment),
        'summary': {
            'count': positions.length,
            'unrealizedPnl': single?.unrealizedPnl,
            'unrealizedPnlCurrency': single?.currency,
            'unrealizedPnlByCurrency': (pnlTotals.length > 1 && complete.length > 0) ? Object.fromEntries (complete.map ((total) => [ total.currency, total.unrealizedPnl ])) : undefined,
            'positions': positions.slice (0, 20).map ((row) => pick (row, [ 'symbol', 'side', 'contracts', 'notional', 'entryPrice', 'markPrice', 'unrealizedPnl', 'leverage' ])),
        },
        positions,
        pnlTotals,
    });
}

// a grid bot's worth of open orders: more than one page, so the view shows its search and pages
export function manyOrdersPayload () {
    const payload = ordersPayload ('live', 'open');
    payload.orders = Array.from ({ 'length': 64 }, (_, i) => order ('5520' + String (1000 + i), 7 + i * 13, (i % 3 === 0) ? 'ETH/USDT' : 'BTC/USDT', 'limit', (i % 2) ? 'sell' : 'buy', (i % 3 === 0) ? round (3100 + i * 7.5) : round (90000 + i * 125), (i % 3 === 0) ? 0.25 : 0.01, 0, 'open'));
    payload.summary = { 'count': payload.orders.length, 'bySide': countBy (payload.orders, 'side'), 'byStatus': countBy (payload.orders, 'status'), 'orders': payload.orders.slice (0, 10).map ((row) => pick (row, [ 'id', 'symbol', 'side', 'type', 'price', 'amount', 'filled', 'status' ])) };
    return payload;
}
