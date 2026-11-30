import { z } from 'zod';
import type { McpServer } from '@modelcontextprotocol/server';
import type { ServerContext } from '../types.js';
import { redact } from '../redact.js';
import { ACCOUNT_VIEWS, registerUiResources, type ViewName } from '../ui.js';
import { run, accountParam, paramsParam, sinceParam, symbolParam, limitParam, limitClampedNotice, environmentMeta, MARKET_TYPES, MAX_SYMBOLS } from './common.js';
import { loadBalance, loadOrderList, loadOpenPositions, walletTypeParam, ORDER_STATUSES, ORDER_DEFAULT_LIMIT, ORDER_MAX_LIMIT } from './read.js';
import { finite, compactMeta, uiResponder, viewToolMeta, viewBase, READ_ONLY } from './ui.js';

// The account views: the read-tier counterparts of the market views in ./ui.ts. Each pairs
// one of the private fetches behind get_balance / get_orders / get_positions (the very same
// functions, ./read.ts) with a ui:// view. The account is resolved and its credentials used
// exactly as by those tools (ctx.pools.getAuthenticated): a configured account name, never a
// key, and nothing about the credentials reaches a result.
//
// The contract is the one every show_* tool has (uiResponder): the model reads a compact
// summary — totals and a few rows — and the rows the view draws are attached only when a view
// will render them. They are the user's own account data going to the user's own host UI,
// which is the point; like every result they pass the redaction choke point, and none of them
// carries a raw exchange payload (`info`).
//
// Exchange data is not trusted to have its type: every row is rebuilt field by field, and a
// value of the wrong type is left out. An amount the exchange did not return stays absent —
// it is never filled in (with zero, or with free + used for a missing total) — so the view
// shows it as missing.
//
// They are local-server tools: their access class is "account", and the hosted server's
// explicit tool list does not include them.

// The cash currencies a balance may be valued in, in order of preference when two of them
// value an account equally well: the dollar currencies first, then the other currencies ccxt
// venues quote their spot markets in (a KRW- or JPY-only venue lists no dollar market at all).
// Deliberately not "any quote currency": a portfolio valued in BTC is not what anyone asks for.
const VALUATION_QUOTES = [ 'USDT', 'USD', 'USDC', 'EUR', 'GBP', 'JPY', 'KRW', 'BRL', 'TRY', 'AUD', 'CAD', 'MXN', 'IDR', 'ZAR', 'INR', 'THB', 'PLN' ];
// The US dollar and the tokens issued to be redeemable for one. A venue does not always list
// a market between two of them, and leaving an account's cash out of its total is the larger
// error — so a holding of one is counted 1:1 in another, but ONLY when the venue lists no
// market between them in either direction (a listed one is always used: pegs do break), and
// never silently: the codes are named in the notice, in meta and in the view payload.
const DOLLAR_PAR = [ 'USD', 'USDT', 'USDC', 'FDUSD', 'DAI', 'TUSD', 'USDP', 'PYUSD' ];
// a longer symbol list overflows the request URL on some venues (binance sends it as a JSON
// array in the query string): past this many markets the whole ticker board is requested
const VALUATION_MAX_SYMBOLS = 40;
export const BALANCE_SUMMARY_ROWS = 10;
export const ORDER_SUMMARY_ROWS = 10;
export const POSITION_SUMMARY_ROWS = 20;

// ---- typed rows ---------------------------------------------------------------------------

interface RowSpec {
    strings: readonly string[];
    numbers: readonly string[];
    booleans: readonly string[];
}

// A row of exactly the fields of `spec` that have their type: a string (an id sent as a
// number is written as one), a finite number, a boolean. Everything else — null, NaN, a
// number sent as a string, an object — is left out, so it reads as "not reported".
function typedRow (source: any, spec: RowSpec): Record<string, any> {
    const row: Record<string, any> = {};
    if (source === null || typeof source !== 'object') {
        return row;
    }
    for (const field of spec.strings) {
        const value = source[field];
        if (typeof value === 'string' && value.length > 0) {
            row[field] = value;
        } else if (finite (value)) {
            row[field] = String (value);
        }
    }
    for (const field of spec.numbers) {
        if (finite (source[field])) {
            row[field] = source[field];
        }
    }
    for (const field of spec.booleans) {
        if (typeof source[field] === 'boolean') {
            row[field] = source[field];
        }
    }
    return row;
}

function pick (row: Record<string, any>, fields: readonly string[]): Record<string, any> {
    const out: Record<string, any> = {};
    for (const field of fields) {
        if (row[field] !== undefined) {
            out[field] = row[field];
        }
    }
    return out;
}

// what the orders view reads of an order (ORDER_FIELDS of ../format.ts, typed)
const ORDER_ROW: RowSpec = {
    'strings': [ 'id', 'clientOrderId', 'datetime', 'symbol', 'type', 'side', 'status', 'timeInForce' ],
    'numbers': [ 'timestamp', 'lastTradeTimestamp', 'price', 'triggerPrice', 'stopLossPrice', 'takeProfitPrice', 'amount', 'cost', 'filled', 'remaining', 'average' ],
    'booleans': [ 'postOnly', 'reduceOnly' ],
};

export function orderRow (order: any): Record<string, any> {
    const row = typedRow (order, ORDER_ROW);
    const fee = order?.fee;
    if (fee !== null && typeof fee === 'object' && finite (fee.cost)) {
        row['fee'] = compactMeta ({ 'cost': fee.cost, 'currency': (typeof fee.currency === 'string' && fee.currency.length > 0) ? fee.currency : undefined });
    }
    return row;
}

// what the positions view reads of a position (POSITION_FIELDS of ../format.ts, typed)
const POSITION_ROW: RowSpec = {
    'strings': [ 'symbol', 'side', 'marginMode', 'datetime' ],
    'numbers': [ 'contracts', 'contractSize', 'notional', 'entryPrice', 'markPrice', 'liquidationPrice', 'unrealizedPnl', 'realizedPnl', 'percentage', 'leverage', 'collateral', 'initialMargin', 'maintenanceMargin', 'timestamp' ],
    'booleans': [ 'hedged' ],
};

export function positionRow (position: any): Record<string, any> {
    return typedRow (position, POSITION_ROW);
}

// ---- balance valuation --------------------------------------------------------------------

export interface BalanceRow {
    code: string;
    free?: number;
    used?: number;
    total?: number;
    price?: number;
    value?: number;
    par?: boolean; // the price is the assumed 1:1 of DOLLAR_PAR, not a market price
}

export function balanceRow (code: string, entry: any): BalanceRow {
    return { code, ...typedRow (entry, { 'strings': [], 'numbers': [ 'free', 'used', 'total' ], 'booleans': [] }) };
}

export interface Valuation {
    quote?: string; // absent when nothing was valued
    totalValue?: number;
    unpriced?: number; // holdings that are not part of totalValue — it is a partial total then
    atPar?: string[]; // codes counted 1:1 with the quote without a market price (see DOLLAR_PAR)
    notice?: string;
}

// A price of zero (venues report last = 0 for a pair that has not traded), a negative or a
// non-finite one is not a valuation: the next source is tried and the holding is otherwise
// reported as unpriced, instead of being counted into the total at nothing.
function tickerPrice (ticker: any): number | undefined {
    if (ticker === undefined || ticker === null) {
        return undefined;
    }
    const positive = (value: any): value is number => finite (value) && value > 0;
    if (positive (ticker.last)) {
        return ticker.last;
    }
    if (positive (ticker.close)) {
        return ticker.close;
    }
    return (positive (ticker.bid) && positive (ticker.ask)) ? (ticker.bid + ticker.ask) / 2 : undefined;
}

function descending (a: number | undefined, b: number | undefined): number {
    if (a === b) {
        return 0;
    }
    if (a === undefined) {
        return 1;
    }
    if (b === undefined) {
        return -1;
    }
    return b - a;
}

// largest holding first; rows that could not be valued follow, largest total first, then the
// rows without a total — the code breaks ties so the order is the same on every call
export function sortBalanceRows (rows: BalanceRow[]): BalanceRow[] {
    return rows.sort ((a, b) => descending (a.value, b.value) || descending (a.total, b.total) || ((a.code < b.code) ? -1 : ((a.code > b.code) ? 1 : 0)));
}

// where the price of one holding comes from, for a given valuation currency
type PriceSource = { kind: 'quote' } | { kind: 'par' } | { kind: 'market', symbol: string, inverse: boolean };

// Best-effort valuation of the rows, in place, in ONE cash currency. Only a row's reported
// total is valued: a row without one is a holding of unknown size, reported as unpriced.
//
// Which currency is decided per account from what it holds and what the venue lists: the
// candidate that values the most holdings wins (a holding counts when it is the currency
// itself, has an active spot market against it in either direction — kraken lists USDT/USD,
// not USD/USDT — or is a dollar currency counted at par, see DOLLAR_PAR). Between equals the
// one the account actually holds wins, then the order of VALUATION_QUOTES. "The first one
// with any market" would value a USD account on a USD venue in USDT and drop its cash and
// every USD-only asset.
//
// Prices come from ONE fetchTickers call: by symbol list while that is short, the whole board
// past VALUATION_MAX_SYMBOLS — truncating the list would have to rank holdings before their
// prices are known, and ranking by unit amount drops exactly the valuable ones (0.5 BTC sorts
// below any dust position of more than half a unit). An exchange without fetchTickers is not
// valued at all — a ticker request per holding would turn one balance call into dozens.
// Nothing here may fail the tool: a balance without values is still the balance.
export async function valueBalances (exchange: any, rows: BalanceRow[]): Promise<Valuation> {
    // a zero balance has nothing to value and must not steer the choice of currency (with
    // nonzeroOnly: false a venue lists hundreds of them)
    const held = rows.filter ((row) => row.total !== 0);
    if (held.length === 0) {
        return {};
    }
    if (!exchange.has?.['fetchTickers']) {
        return { 'notice': 'holdings are not valued: ' + exchange.id + ' has no fetchTickers' };
    }
    const markets = exchange.markets ?? {};
    const listed = (symbol: string) => Object.prototype.hasOwnProperty.call (markets, symbol) && markets[symbol] !== null && typeof markets[symbol] === 'object' && markets[symbol].active !== false;
    const sourceOf = (code: string, quote: string): PriceSource | undefined => {
        if (code === quote) {
            return { 'kind': 'quote' };
        }
        if (listed (code + '/' + quote)) {
            return { 'kind': 'market', 'symbol': code + '/' + quote, 'inverse': false };
        }
        if (listed (quote + '/' + code)) {
            return { 'kind': 'market', 'symbol': quote + '/' + code, 'inverse': true };
        }
        return (DOLLAR_PAR.includes (code) && DOLLAR_PAR.includes (quote)) ? { 'kind': 'par' } : undefined;
    };
    let quote: string | undefined = undefined;
    let best = 0;
    let bestHeld = false;
    for (const candidate of VALUATION_QUOTES) {
        const covered = held.filter ((row) => sourceOf (row.code, candidate) !== undefined).length;
        const isHeld = held.some ((row) => row.code === candidate);
        if (covered > best || (covered === best && covered > 0 && isHeld && !bestHeld)) {
            quote = candidate;
            best = covered;
            bestHeld = isHeld;
        }
    }
    if (quote === undefined) {
        return { 'notice': 'holdings are not valued: ' + exchange.id + ' lists no market for them against a currency they could be valued in (' + VALUATION_QUOTES.slice (0, 4).join (', ') + ', …)' };
    }
    const chosen = quote;
    const symbols: string[] = [];
    for (const row of held) {
        const source = sourceOf (row.code, chosen);
        // a row without a reported total is not valued, so its price is not asked for
        if (row.total !== undefined && source !== undefined && source.kind === 'market' && !symbols.includes (source.symbol)) {
            symbols.push (source.symbol);
        }
    }
    let tickers: Record<string, any> = {};
    if (symbols.length > 0) {
        try {
            if (symbols.length <= VALUATION_MAX_SYMBOLS) {
                tickers = (await exchange.fetchTickers (symbols)) ?? {};
            } else {
                // without symbols a venue with several market types answers for its default
                // one, and every market here is a spot market — say so when the instance
                // defaults elsewhere (params.type is how ccxt overrides defaultType per call)
                const defaultType = exchange.options?.['defaultType'];
                tickers = (await exchange.fetchTickers (undefined, (typeof defaultType === 'string' && defaultType !== 'spot') ? { 'type': 'spot' } : {})) ?? {};
            }
        } catch (e: any) {
            return { 'notice': 'holdings are not valued: fetching prices failed (' + redact (String (e?.message ?? e)).slice (0, 200) + ')' };
        }
    }
    let totalValue = 0;
    let unpriced = 0;
    const atPar: string[] = [];
    for (const row of held) {
        const source = sourceOf (row.code, chosen);
        let price: number | undefined = undefined;
        if (source !== undefined && source.kind === 'market') {
            const quoted = tickerPrice (Object.prototype.hasOwnProperty.call (tickers, source.symbol) ? tickers[source.symbol] : undefined);
            price = (quoted === undefined || !source.inverse) ? quoted : 1 / quoted;
        } else if (source !== undefined) {
            price = 1;
        }
        if (row.total === undefined || price === undefined || !finite (price) || !finite (row.total * price)) {
            unpriced += 1;
            continue;
        }
        row.price = (source!.kind === 'market') ? Number (price.toPrecision (12)) : price;
        row.value = Number ((row.total * price).toPrecision (12));
        if (source!.kind === 'par') {
            row.par = true;
            atPar.push (row.code);
        }
        totalValue += row.value;
    }
    const notices = [
        (unpriced > 0) ? unpriced + ' of ' + held.length + ' currencies could not be priced in ' + chosen + ' and are not part of totalValue, which is therefore a partial total' : undefined,
        (atPar.length > 0) ? atPar.join (', ') + ' ' + ((atPar.length === 1) ? 'is' : 'are') + ' counted 1:1 with ' + chosen + ': ' + exchange.id + ' lists no market between them, and both are US-dollar currencies — an assumption, not a market price' : undefined,
    ].filter ((entry) => entry !== undefined);
    return compactMeta ({
        'quote': chosen,
        'totalValue': Number (totalValue.toPrecision (12)),
        'unpriced': (unpriced > 0) ? unpriced : undefined,
        'atPar': (atPar.length > 0) ? atPar : undefined,
        'notice': (notices.length > 0) ? notices.join ('; ') : undefined,
    });
}

// ---- positions ----------------------------------------------------------------------------

// The currency a position's PnL is denominated in: the market's settle currency, or its quote
// where it names none (a spot-margin position). A position on a market this instance did not
// load is read from the unified symbol itself, BASE/QUOTE:SETTLE[-EXPIRY].
export function pnlCurrency (exchange: any, symbol: any): string | undefined {
    const markets = exchange?.markets;
    const market = (typeof symbol === 'string' && markets && Object.prototype.hasOwnProperty.call (markets, symbol)) ? markets[symbol] : undefined;
    for (const code of [ market?.settle, market?.quote ]) {
        if (typeof code === 'string' && code.length > 0) {
            return code;
        }
    }
    const codes = /^[^\/:\s]+\/([^\/:\s]+)(?::([^\-:\s]+))?/.exec (String (symbol ?? '')) ?? [];
    return codes[2] ?? codes[1];
}

export interface PnlTotal {
    currency?: string; // absent for positions whose currency could not be told
    positions: number;
    unrealizedPnl?: number; // absent when a position of this currency reports none
}

// Unrealized PnL adds up only within one currency: 150 USDT and -0.02 BTC are not 149.98 of
// anything. One entry per currency, in order of first appearance; a currency in which some
// position reports no PnL gets no figure — a partial sum would read as the total.
export function pnlTotals (exchange: any, positions: any[]): PnlTotal[] {
    const groups = new Map<string, { total: PnlTotal, sum: number, known: boolean }> ();
    for (const position of positions) {
        const currency = pnlCurrency (exchange, position?.symbol);
        const key = currency ?? '';
        let group = groups.get (key);
        if (group === undefined) {
            group = { 'total': (currency === undefined) ? { 'positions': 0 } : { currency, 'positions': 0 }, 'sum': 0, 'known': currency !== undefined };
            groups.set (key, group);
        }
        group.total.positions += 1;
        if (finite (position?.unrealizedPnl)) {
            group.sum += position.unrealizedPnl;
        } else {
            group.known = false;
        }
    }
    return [ ...groups.values () ].map ((group) => (group.known ? { ...group.total, 'unrealizedPnl': Number (group.sum.toPrecision (12)) } : group.total));
}

// ---- orders -------------------------------------------------------------------------------

// newest first; orders without a timestamp keep their relative order at the end
export function sortOrdersNewestFirst (orders: any[]): any[] {
    return orders.map ((order, index) => ({ order, index }))
        .sort ((a, b) => descending (finite (a.order.timestamp) ? a.order.timestamp : undefined, finite (b.order.timestamp) ? b.order.timestamp : undefined) || (a.index - b.index))
        .map ((entry) => entry.order);
}

export function countBy (rows: any[], field: string): Record<string, number> {
    const counts: Record<string, number> = {};
    for (const row of rows) {
        const key = row[field];
        if (typeof key === 'string' && key.length > 0) {
            counts[key] = (Object.prototype.hasOwnProperty.call (counts, key) ? counts[key] : 0) + 1;
        }
    }
    return counts;
}

// ---- output schemas -----------------------------------------------------------------------
// Same conventions as ./ui.ts: every top-level key named, rows described by their value types,
// the dataset optional (present only when meta.ui is "displayed" or "attached").

const accountBase = {
    ...viewBase,
    'account': z.string (),
    'environment': z.enum ([ 'live', 'sandbox', 'demo' ]),
};
const balanceRowSchema = z.object ({ 'code': z.string () }).catchall (z.union ([ z.number (), z.boolean () ]));
const feeSchema = z.object ({ 'cost': z.number (), 'currency': z.string ().optional () });
const typedRowSchema = z.record (z.string (), z.union ([ z.number (), z.string (), z.boolean (), feeSchema ]));
const counts = z.record (z.string (), z.number ());

export const BALANCE_OUTPUT = z.object ({
    'view': z.literal ('balance'),
    ...accountBase,
    'timestamp': z.number ().optional (),
    'datetime': z.string ().optional (),
    'hiddenZeroBalances': z.number ().int (),
    'summary': z.object ({ 'currencies': z.number ().int (), 'quote': z.string ().optional (), 'totalValue': z.number ().optional (), 'largest': z.array (balanceRowSchema) }),
    'balances': z.array (balanceRowSchema).optional (),
    'quote': z.string ().optional (),
    'totalValue': z.number ().optional (),
    'unpricedCurrencies': z.number ().int ().optional (),
    'valuedAtPar': z.array (z.string ()).optional (),
});

export const ORDERS_OUTPUT = z.object ({
    'view': z.literal ('orders'),
    ...accountBase,
    'status': z.string (),
    'symbol': z.string ().optional (),
    'limit': z.number ().int (),
    'hasMore': z.boolean (),
    'summary': z.object ({ 'count': z.number ().int (), 'bySide': counts, 'byStatus': counts, 'orders': z.array (typedRowSchema) }),
    'orders': z.array (typedRowSchema).optional (),
});

export const POSITIONS_OUTPUT = z.object ({
    'view': z.literal ('positions'),
    ...accountBase,
    'summary': z.object ({ 'count': z.number ().int (), 'unrealizedPnl': z.number ().optional (), 'unrealizedPnlCurrency': z.string ().optional (), 'unrealizedPnlByCurrency': counts.optional (), 'positions': z.array (typedRowSchema) }),
    'positions': z.array (typedRowSchema).optional (),
    'pnlTotals': z.array (z.object ({ 'currency': z.string ().optional (), 'positions': z.number ().int (), 'unrealizedPnl': z.number ().optional () })).optional (),
});

const BALANCE_SUMMARY_FIELDS = [ 'code', 'free', 'used', 'total', 'value' ];
const ORDER_SUMMARY_FIELDS = [ 'id', 'symbol', 'side', 'type', 'price', 'amount', 'filled', 'status' ];
const POSITION_SUMMARY_FIELDS = [ 'symbol', 'side', 'contracts', 'notional', 'entryPrice', 'markPrice', 'unrealizedPnl', 'leverage' ];

// ---- registration -------------------------------------------------------------------------

export function registerAccountUiTools (server: McpServer, ctx: ServerContext): void {
    const respond = uiResponder (server, ctx);
    // the views whose tool this server's profile registered: only those get their resource
    const registered: ViewName[] = [];
    const track = (view: ViewName, tool: unknown) => {
        if (tool !== undefined) {
            registered.push (view);
        }
    };
    const accountFields = (exchange: any, account: any) => {
        const env = environmentMeta (account);
        return { 'exchange': String (exchange.id), 'exchangeName': String (exchange.name ?? exchange.id), 'account': env['account'], 'environment': env['environment'] };
    };

    track ('balance', server.registerTool ('show_balance', {
        'title': 'Show account balance',
        'description': 'Render an account\'s holdings as an interactive view (free, in orders, total per currency and, where the exchange lists prices, an estimated value in one cash currency) when the user asks to see their balance or portfolio. Returns a compact summary (estimated total, largest holdings); get_balance returns every row. totalValue is an estimate: meta.totalValuePartial / meta.unpricedCurrencies flag holdings missing from it, meta.valuedAtPar those counted 1:1.',
        'inputSchema': z.object ({
            'account': accountParam,
            'nonzeroOnly': z.boolean ().optional ().describe ('default true; false also shows currencies with a zero balance'),
            'marketType': walletTypeParam.describe ('wallet/market type when the exchange has several ("spot", "swap", "future", "funding") — overrides the account default'),
            'params': paramsParam,
        }),
        'outputSchema': BALANCE_OUTPUT,
        'annotations': READ_ONLY,
        '_meta': viewToolMeta (ctx, 'balance'),
    }, async ({ account: accountName, nonzeroOnly, marketType, params }) => run ({ 'tool': 'show_balance', 'account': accountName, 'exchange': ctx.config.accounts[accountName]?.exchange }, async () => {
        const { exchange, account } = await ctx.pools.getAuthenticated (accountName);
        const { balance, currencies, hidden } = await loadBalance (exchange, { nonzeroOnly, marketType, params });
        const rows = Object.entries (currencies).map (([ code, entry ]) => balanceRow (code, entry));
        let valuation: Valuation;
        try {
            valuation = await valueBalances (exchange, rows);
        } catch (e: any) {
            // valueBalances contains its own fetch; this guards anything else (an unexpected
            // market or ticker shape) — the balance is still shown, without values
            for (const row of rows) {
                delete row.price;
                delete row.value;
                delete row.par;
            }
            valuation = { 'notice': 'holdings are not valued: ' + redact (String (e?.message ?? e)).slice (0, 200) };
        }
        sortBalanceRows (rows);
        const largest = rows.slice (0, BALANCE_SUMMARY_ROWS).map ((row) => pick (row as any, BALANCE_SUMMARY_FIELDS));
        const timestamp = finite (balance.timestamp) ? balance.timestamp : undefined;
        const datetime = (typeof balance.datetime === 'string' && balance.datetime.length > 0) ? balance.datetime : undefined;
        return respond ({
            'view': 'balance',
            'fallbackTool': 'get_balance',
            'summary': compactMeta ({ 'currencies': rows.length, 'quote': valuation.quote, 'totalValue': valuation.totalValue, largest }),
            'meta': {
                ...environmentMeta (account),
                timestamp,
                datetime,
                'hiddenZeroBalances': hidden,
                'omitted': (rows.length > largest.length) ? rows.length - largest.length : undefined,
                // a total that leaves holdings out must not be reported as the account's worth
                'totalValuePartial': (valuation.unpriced !== undefined) ? true : undefined,
                'unpricedCurrencies': valuation.unpriced,
                'valuedAtPar': valuation.atPar,
            },
            'notices': [ valuation.notice ],
            'base': { ...accountFields (exchange, account), timestamp, datetime, 'hiddenZeroBalances': hidden },
            'dataset': compactMeta ({
                'balances': rows,
                'quote': valuation.quote,
                'totalValue': valuation.totalValue,
                'unpricedCurrencies': valuation.unpriced,
                'valuedAtPar': valuation.atPar,
            }),
        });
    })));

    track ('orders', server.registerTool ('show_orders', {
        'title': 'Show orders',
        'description': 'Render an account\'s orders as an interactive, sortable list when the user asks to see their orders. Many exchanges require a symbol. Returns a compact summary (counts by side and status, the newest orders); get_orders returns every order, or one by id.',
        'inputSchema': z.object ({
            'account': accountParam,
            'symbol': symbolParam ('unified symbol (required by many exchanges for list queries)').optional (),
            'status': z.enum (ORDER_STATUSES).optional ().describe ('"open" (default), "closed", "canceled" or "all"'),
            'since': sinceParam,
            'limit': limitParam ('max orders (default ' + ORDER_DEFAULT_LIMIT + ', max ' + ORDER_MAX_LIMIT + ')'),
            'params': paramsParam,
        }),
        'outputSchema': ORDERS_OUTPUT,
        'annotations': READ_ONLY,
        '_meta': viewToolMeta (ctx, 'orders'),
    }, async ({ account: accountName, symbol, status, since, limit, params }) => run ({ 'tool': 'show_orders', 'account': accountName, 'exchange': ctx.config.accounts[accountName]?.exchange }, async () => {
        const { exchange, account } = await ctx.pools.getAuthenticated (accountName);
        const list = await loadOrderList (exchange, { symbol, status, since, limit, params });
        if ('error' in list) {
            return list.error;
        }
        const orders = sortOrdersNewestFirst (list.orders.map (orderRow));
        const newest = orders.slice (0, ORDER_SUMMARY_ROWS).map ((order) => pick (order, ORDER_SUMMARY_FIELDS));
        return respond ({
            'view': 'orders',
            'fallbackTool': 'get_orders',
            'summary': { 'count': orders.length, 'bySide': countBy (orders, 'side'), 'byStatus': countBy (orders, 'status'), 'orders': newest },
            'meta': {
                ...environmentMeta (account),
                'status': list.status,
                symbol,
                'count': orders.length,
                'hasMore': list.hasMore,
                'omitted': (orders.length > newest.length) ? orders.length - newest.length : undefined,
                'limitClamped': list.clamped,
            },
            'notices': [
                limitClampedNotice (list.clamped),
                list.hasMore ? 'the list reached the limit: more orders may exist — page with since, or narrow it with symbol' : undefined,
            ],
            'base': { ...accountFields (exchange, account), 'status': list.status, symbol, 'limit': list.limit, 'hasMore': list.hasMore },
            'dataset': { orders },
        });
    })));

    track ('positions', server.registerTool ('show_positions', {
        'title': 'Show open positions',
        'description': 'Render an account\'s open derivatives positions as an interactive view (size, entry, mark and liquidation price, unrealized PnL, leverage) when the user asks to see their positions. Returns a compact summary (count, unrealized PnL per settle currency — never added across currencies, the main fields per position); get_positions returns every field.',
        'inputSchema': z.object ({
            'account': accountParam,
            'symbols': z.array (symbolParam ('unified symbol')).max (MAX_SYMBOLS).optional ().describe ('restrict to these unified symbols'),
            'marketType': z.enum (MARKET_TYPES).optional ().describe ('derivatives type to query when the exchange has several (e.g. "swap", "future") — overrides the account default'),
            'params': paramsParam,
        }),
        'outputSchema': POSITIONS_OUTPUT,
        'annotations': READ_ONLY,
        '_meta': viewToolMeta (ctx, 'positions'),
    }, async ({ account: accountName, symbols, marketType, params }) => run ({ 'tool': 'show_positions', 'account': accountName, 'exchange': ctx.config.accounts[accountName]?.exchange }, async () => {
        const { exchange, account } = await ctx.pools.getAuthenticated (accountName);
        const list = await loadOpenPositions (exchange, { symbols, marketType, params });
        if ('error' in list) {
            return list.error;
        }
        const positions = list.positions.map (positionRow);
        // PnL is totalled per settle currency (pnlTotals): one figure with its currency when the
        // account has a single one, a map when it has several, and nothing for a currency in
        // which a position reports no PnL
        const totals = pnlTotals (exchange, positions);
        const complete = totals.filter ((total) => total.currency !== undefined && total.unrealizedPnl !== undefined);
        const single = (totals.length === 1 && complete.length === 1) ? complete[0] : undefined;
        const silent = totals.filter ((total) => total.unrealizedPnl === undefined);
        const top = positions.slice (0, POSITION_SUMMARY_ROWS).map ((position) => pick (position, POSITION_SUMMARY_FIELDS));
        return respond ({
            'view': 'positions',
            'fallbackTool': 'get_positions',
            'summary': compactMeta ({
                'count': positions.length,
                'unrealizedPnl': single?.unrealizedPnl,
                'unrealizedPnlCurrency': single?.currency,
                'unrealizedPnlByCurrency': (totals.length > 1 && complete.length > 0) ? Object.fromEntries (complete.map ((total) => [ total.currency, total.unrealizedPnl ])) : undefined,
                'positions': top,
            }),
            'meta': {
                ...environmentMeta (account),
                'count': positions.length,
                'omitted': (positions.length > top.length) ? positions.length - top.length : undefined,
            },
            'notices': [
                (totals.length > 1) ? 'positions settle in ' + totals.length + ' currencies (' + totals.map ((total) => total.currency ?? 'unknown').join (', ') + '): unrealized PnL is totalled per currency in unrealizedPnlByCurrency and must not be added across them' : undefined,
                (silent.length > 0) ? 'no unrealized PnL total for ' + silent.map ((total) => total.currency ?? 'positions of unknown currency').join (', ') + ': not every position reports it' : undefined,
            ],
            'base': accountFields (exchange, account),
            'dataset': { positions, 'pnlTotals': totals },
        });
    })));

    registerUiResources (server, ctx.ui.views, { 'publicCache': ctx.hosted, 'resourceMeta': ctx.ui.resourceMeta, 'views': ACCOUNT_VIEWS.filter ((view) => registered.includes (view)) });
}
