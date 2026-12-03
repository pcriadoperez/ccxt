import { z } from 'zod';
import type { McpServer } from '@modelcontextprotocol/server';
import type { ServerContext } from '../types.js';
import { accountSummary } from '../types.js';
import { ok, project, ORDER_FIELDS, TRADE_FIELDS, POSITION_FIELDS, type Envelope } from '../format.js';
import { run, clampLimit, limitParam, limitClamped, withLimitClamped, parseSince, accountParam, paramsParam, sinceParam, environmentMeta, symbolParam, MARKET_TYPES, MAX_SYMBOLS, MAX_TEXT_LENGTH, MAX_CODE_LENGTH, type LimitClamped } from './common.js';

// ---- the fetch-and-shape halves of get_balance / get_orders / get_positions ---------------
// The account views (show_balance / show_orders / show_positions, ./ui-account.ts) call the
// same functions, so a data tool and the view of the same account can never disagree about
// which rows exist or how they are projected.

// Not the market-type enum: wallet types are exchange-specific ("funding", "savings", …). The
// value only becomes params.type on fetchBalance — never part of a path or an instance key —
// so a bounded identifier is enough
export const walletTypeParam = z.string ().regex (/^[A-Za-z][A-Za-z0-9_-]{0,31}$/).optional ();
export const ORDER_STATUSES = [ 'open', 'closed', 'canceled', 'all' ] as const;
export const ORDER_DEFAULT_LIMIT = 50;
export const ORDER_MAX_LIMIT = 200;

export interface BalanceQuery {
    nonzeroOnly?: boolean;
    marketType?: string;
    params?: Record<string, any>;
}

export interface BalanceRows {
    balance: any; // the ccxt balance structure — callers read only its timestamp/datetime
    currencies: Record<string, { free: any, used: any, total: any }>;
    hidden: number; // zero rows left out because nonzeroOnly was not false
}

export async function loadBalance (exchange: any, query: BalanceQuery): Promise<BalanceRows> {
    const requestParams = { ...(query.params ?? {}) };
    if (query.marketType !== undefined) {
        requestParams['type'] = query.marketType;
    }
    const balance = (await exchange.fetchBalance (requestParams)) ?? {};
    const skipKeys = new Set ([ 'info', 'free', 'used', 'total', 'timestamp', 'datetime', 'debt' ]);
    const currencies: Record<string, any> = {};
    let hidden = 0;
    for (const [ code, entry ] of Object.entries (balance)) {
        if (skipKeys.has (code) || entry === null || typeof entry !== 'object') {
            continue;
        }
        const row = entry as any;
        const isZero = !row.total && !row.free && !row.used;
        if (isZero && query.nonzeroOnly !== false) {
            hidden += 1;
            continue;
        }
        currencies[code] = { 'free': row.free, 'used': row.used, 'total': row.total };
    }
    return { balance, currencies, hidden };
}

export interface OrderListQuery {
    symbol?: string;
    status?: string;
    since?: number | string;
    limit?: number;
    params?: Record<string, any>;
}

export type OrderList = { status: string, orders: any[], hasMore: boolean, limit: number, clamped: LimitClamped | undefined } | { error: Envelope };

export async function loadOrderList (exchange: any, query: OrderListQuery): Promise<OrderList> {
    const statusValue = query.status ?? 'open';
    const methodByStatus: Record<string, string[]> = {
        'open': [ 'fetchOpenOrders' ],
        'closed': [ 'fetchClosedOrders', 'fetchCanceledAndClosedOrders' ],
        'canceled': [ 'fetchCanceledOrders', 'fetchCanceledAndClosedOrders' ],
        'all': [ 'fetchOrders' ],
    };
    // own keys only: a status of "constructor" is not a method list
    const candidates = Object.prototype.hasOwnProperty.call (methodByStatus, statusValue) ? methodByStatus[statusValue] : undefined;
    if (candidates === undefined) {
        return { 'error': { 'ok': false, 'error': { 'code': 'BAD_REQUEST', 'message': 'unknown status ' + JSON.stringify (statusValue), 'retryable': false, 'hint': 'status must be one of: ' + ORDER_STATUSES.join (', ') } } };
    }
    const method = candidates.find ((name) => exchange.has?.[name]);
    if (method === undefined) {
        const supported = Object.keys (methodByStatus).filter ((key) => methodByStatus[key].some ((name) => exchange.has?.[name]));
        return { 'error': { 'ok': false, 'error': { 'code': 'NOT_SUPPORTED', 'message': exchange.id + ' has no method for status "' + statusValue + '" order lists', 'retryable': false, 'hint': 'statuses this exchange supports: ' + supported.join (', ') } } };
    }
    const orderLimit = clampLimit (query.limit, ORDER_DEFAULT_LIMIT, ORDER_MAX_LIMIT);
    const orders = (await exchange[method] (query.symbol, parseSince (exchange, query.since), orderLimit, query.params ?? {})) ?? [];
    // the combined fallback returns both statuses — filter so the payload matches
    // the status the caller asked for
    const filtered = (method === 'fetchCanceledAndClosedOrders' && statusValue !== 'all')
        ? orders.filter ((order: any) => order?.status === statusValue)
        : orders;
    return {
        'status': statusValue,
        'orders': filtered.map ((order: any) => project (order, ORDER_FIELDS)),
        'hasMore': orders.length >= orderLimit,
        'limit': orderLimit,
        'clamped': limitClamped (query.limit, orderLimit),
    };
}

export interface PositionQuery {
    symbols?: string[];
    marketType?: string;
    params?: Record<string, any>;
}

export type PositionList = { positions: any[] } | { error: Envelope };

export async function loadOpenPositions (exchange: any, query: PositionQuery): Promise<PositionList> {
    if (!exchange.has?.['fetchPositions']) {
        return { 'error': { 'ok': false, 'error': { 'code': 'NOT_SUPPORTED', 'message': exchange.id + ' has no fetchPositions (spot-only exchange?)', 'retryable': false, 'hint': 'use get_balance for spot holdings' } } };
    }
    const requestParams = { ...(query.params ?? {}) };
    if (query.marketType !== undefined) {
        requestParams['type'] = query.marketType;
    }
    const positions = (await exchange.fetchPositions (query.symbols, requestParams)) ?? [];
    const open = positions.filter ((position: any) => {
        if (position === undefined || position === null) {
            return false;
        }
        const contracts = position.contracts;
        if (contracts !== undefined && contracts !== null) {
            return Number (contracts) !== 0;
        }
        const notional = position.notional;
        if (notional !== undefined && notional !== null) {
            return Number (notional) !== 0;
        }
        // some exchanges omit "contracts"/"notional" for open positions; keep them rather than guessing
        return true;
    });
    return { 'positions': open.map ((position: any) => project (position, POSITION_FIELDS)) };
}

// ---- the tools --------------------------------------------------------------------------------

export function registerReadTools (server: McpServer, ctx: ServerContext): void {
    server.registerTool ('list_accounts', {
        'title': 'List configured accounts',
        'description': 'Locally configured named exchange accounts. Returns aliases and capability flags only — credential values are never exposed by any tool.',
        'inputSchema': z.object ({}),
        'annotations': { 'readOnlyHint': true, 'destructiveHint': false, 'idempotentHint': true, 'openWorldHint': false },
    }, async () => run ({ 'tool': 'list_accounts' }, async () => {
        const accounts = Object.values (ctx.config.accounts).map ((account) => accountSummary (account as any));
        return ok (accounts, {
            'count': accounts.length,
            'notice': (accounts.length === 0) ? 'no accounts configured — add one to the ccxt-mcp config file (see get_safety_status for the path)' : undefined,
        });
    }));

    server.registerTool ('get_balance', {
        'title': 'Get account balance',
        'description': 'Balances for a named account. Returns non-zero balances by default (exchanges report every listed currency — hundreds of zero rows).',
        'inputSchema': z.object ({
            'account': accountParam,
            'nonzeroOnly': z.boolean ().optional ().describe ('default true; false returns every currency'),
            'marketType': walletTypeParam.describe ('wallet/market type to query when the exchange has several (e.g. "spot", "swap", "future", "funding") — overrides the account default'),
            'params': paramsParam,
        }),
        'annotations': { 'readOnlyHint': true, 'destructiveHint': false, 'openWorldHint': true },
    }, async ({ account: accountName, nonzeroOnly, marketType, params }) => run ({ 'tool': 'get_balance', 'account': accountName, 'exchange': ctx.config.accounts[accountName]?.exchange }, async () => {
        const { exchange, account } = await ctx.pools.getAuthenticated (accountName);
        const { balance, currencies, hidden } = await loadBalance (exchange, { nonzeroOnly, marketType, params });
        return ok (currencies, {
            ...environmentMeta (account),
            'timestamp': balance.timestamp,
            'datetime': balance.datetime,
            'hiddenZeroBalances': hidden,
        });
    }));

    server.registerTool ('get_orders', {
        'title': 'Get orders',
        'description': 'Orders for a named account: one order by id, or a list filtered by status ("open" default, "closed", "canceled", "all"). Many exchanges require a symbol for list queries.',
        'inputSchema': z.object ({
            'account': accountParam,
            'id': z.string ().min (1).max (MAX_TEXT_LENGTH).optional ().describe ('order id — fetches that single order'),
            'symbol': symbolParam ('unified symbol (required by many exchanges for list queries)').optional (),
            'status': z.string ().max (MAX_CODE_LENGTH).optional ().describe ('"open" (default), "closed", "canceled" or "all"'),
            'since': sinceParam,
            'limit': limitParam ('max orders (default ' + ORDER_DEFAULT_LIMIT + ', max ' + ORDER_MAX_LIMIT + ')'),
            'includeInfo': z.boolean ().optional ().describe ('include the raw exchange payload (single order only)'),
            'params': paramsParam,
        }),
        'annotations': { 'readOnlyHint': true, 'destructiveHint': false, 'openWorldHint': true },
    }, async ({ account: accountName, id, symbol, status, since, limit, includeInfo, params }) => run ({ 'tool': 'get_orders', 'account': accountName, 'exchange': ctx.config.accounts[accountName]?.exchange }, async () => {
        const { exchange, account } = await ctx.pools.getAuthenticated (accountName);
        if (id !== undefined) {
            const order = await exchange.fetchOrder (id, symbol, params ?? {});
            return ok (includeInfo === true ? order : project (order, ORDER_FIELDS), environmentMeta (account));
        }
        const list = await loadOrderList (exchange, { symbol, status, since, limit, params });
        if ('error' in list) {
            return list.error;
        }
        return ok (list.orders, withLimitClamped ({
            ...environmentMeta (account),
            'status': list.status,
            'count': list.orders.length,
            'hasMore': list.hasMore,
        }, list.clamped));
    }));

    server.registerTool ('get_my_trades', {
        'title': 'Get account trade history',
        'description': "The account's own executed trades (fills). Many exchanges require a symbol.",
        'inputSchema': z.object ({
            'account': accountParam,
            'symbol': symbolParam ('unified symbol').optional (),
            'since': sinceParam,
            'limit': limitParam ('max trades (default 50, max 200)'),
            'params': paramsParam,
        }),
        'annotations': { 'readOnlyHint': true, 'destructiveHint': false, 'openWorldHint': true },
    }, async ({ account: accountName, symbol, since, limit, params }) => run ({ 'tool': 'get_my_trades', 'account': accountName, 'exchange': ctx.config.accounts[accountName]?.exchange }, async () => {
        const { exchange, account } = await ctx.pools.getAuthenticated (accountName);
        const tradeLimit = clampLimit (limit, 50, 200);
        const trades = await exchange.fetchMyTrades (symbol, parseSince (exchange, since), tradeLimit, params ?? {});
        return ok (trades.map ((trade: any) => project (trade, TRADE_FIELDS)), withLimitClamped ({
            ...environmentMeta (account),
            'count': trades.length,
            'hasMore': trades.length >= tradeLimit,
        }, limitClamped (limit, tradeLimit)));
    }));

    server.registerTool ('get_positions', {
        'title': 'Get open positions',
        'description': 'Open derivatives positions for a named account (prediction-market positions on prediction exchanges).',
        'inputSchema': z.object ({
            'account': accountParam,
            'symbols': z.array (symbolParam ('unified symbol')).max (MAX_SYMBOLS).optional ().describe ('restrict to these unified symbols'),
            'marketType': z.enum (MARKET_TYPES).optional ().describe ('derivatives type to query when the exchange has several (e.g. "swap", "future") — overrides the account default'),
            'params': paramsParam,
        }),
        'annotations': { 'readOnlyHint': true, 'destructiveHint': false, 'openWorldHint': true },
    }, async ({ account: accountName, symbols, marketType, params }) => run ({ 'tool': 'get_positions', 'account': accountName, 'exchange': ctx.config.accounts[accountName]?.exchange }, async () => {
        const { exchange, account } = await ctx.pools.getAuthenticated (accountName);
        const list = await loadOpenPositions (exchange, { symbols, marketType, params });
        if ('error' in list) {
            return list.error;
        }
        return ok (list.positions, { ...environmentMeta (account), 'count': list.positions.length });
    }));
}
