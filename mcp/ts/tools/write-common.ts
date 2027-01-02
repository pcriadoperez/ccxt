import crypto from 'crypto';
import { z } from 'zod';
import type { JournalRecord } from '../journal.js';
import { MAX_TEXT_LENGTH } from './common.js';
import type { ServerContext, AccountConfig } from '../types.js';
import { accountEnvironment } from '../types.js';
import { toErrorEnvelope, reconcileWith } from '../errors.js';
import type { Envelope } from '../format.js';
import { SafetyError } from '../safety.js';

export interface WriteCall {
    account: AccountConfig;
    tool: string;
    method: string;
    params?: any;
    computed?: Record<string, any>;
    clientOrderId?: string;
    writeKey?: string;
}

// journaled write dispatch: intent (fsync) -> call -> result | error. A timeout or network
// failure after dispatch maps to UNKNOWN_OUTCOME (never auto-retried) with the intent's
// clientOrderId in the reconcile hint.
export async function executeWrite (ctx: ServerContext, call: WriteCall, fn: () => Promise<any>): Promise<{ result?: any, error?: Envelope, cause?: any, intentId: string }> {
    const intentId = crypto.randomUUID ();
    const base = {
        'ts': new Date ().toISOString (),
        intentId,
        'account': call.account.name,
        'exchange': call.account.exchange,
        'environment': accountEnvironment (call.account),
        'tool': call.tool,
        'method': call.method,
    };
    ctx.journal.append ({ ...base, 'event': 'intent', 'params': call.params, 'computed': call.computed, 'clientOrderId': call.clientOrderId, 'writeKey': call.writeKey }, true);
    try {
        const result = await fn ();
        ctx.journal.append ({ ...base, 'ts': new Date ().toISOString (), 'event': 'result', 'outcome': summarizeOutcome (result), 'clientOrderId': call.clientOrderId });
        return { result, intentId };
    } catch (error: any) {
        const envelope: any = toErrorEnvelope (error, {
            'exchange': call.account.exchange,
            'account': call.account.name,
            'tool': call.tool,
            'mutating': true,
            'clientOrderId': call.clientOrderId,
        });
        if (envelope.error.code === 'UNKNOWN_OUTCOME') {
            envelope.error['intentId'] = intentId;
        }
        ctx.journal.append ({ ...base, 'ts': new Date ().toISOString (), 'event': 'error', 'error': { 'code': envelope.error.code, 'message': String (error?.message ?? error) }, 'clientOrderId': call.clientOrderId });
        return {
            'error': envelope,
            // the original exception, for callers (execute_route) that must rethrow it so the
            // caller's own error-class logic (e.g. OrderRouter's outcome-unknown test) still works
            'cause': error,
            intentId,
        };
    }
}

export const reconciledParam = z.array (z.string ().max (MAX_TEXT_LENGTH)).max (20).optional ().describe ('UNRESOLVED_WRITE ids, once checked');

// Identifies "the same write again". Deliberately coarse: a model retrying a lost order often
// adjusts its size, price or type, so an order is its symbol and side, nothing more
export function writeKey (...parts: (string | undefined)[]): string {
    return JSON.stringify (parts.map ((part) => part ?? null));
}

export const orderKey = (symbol: string, side: string): string => writeKey ('order', symbol, side);

// The guard behind UNKNOWN_OUTCOME's "do NOT resubmit": while an earlier write with the same
// key may have gone through, a repeat is refused here, before any preview or dispatch. It reads
// the journal, so it holds across restarts. Returns the intents the caller says it reconciled;
// confirm the call (forced), then pass them to acknowledgeReconciled. Call under the account lock.
export function requireReconciled (ctx: ServerContext, account: AccountConfig, tool: string, method: string, key: string, reconciled: string[] = []): JournalRecord[] {
    const unresolved: JournalRecord[] = ctx.journal.unresolvedWrites (account.name, key);
    const open = unresolved.filter ((record) => !reconciled.includes (record.intentId));
    if (open.length === 0) {
        return unresolved;
    }
    const names = open.map ((record) => record.intentId + ' (' + record.tool + ' at ' + record.ts + ((record.clientOrderId !== undefined) ? ', clientOrderId ' + record.clientOrderId : '') + ')');
    const error = new SafetyError ('UNRESOLVED_WRITE', 'nothing was sent: an earlier matching write on account ' + JSON.stringify (account.name) + ' has an unknown outcome and may already have been executed — intent ' + names.join (', '),
        'check what became of it with ' + reconcileWith (open[0].tool) + '. If it went through, do not repeat it. If another one is still wanted, tell the user what you found and call again with "reconciledIds": ' + JSON.stringify (open.map ((record) => record.intentId)));
    journalRejection (ctx, account, tool, method, error, { 'unresolved': open.map ((record) => record.intentId) });
    throw error;
}

// shown in the preview, so whoever confirms knows a duplicate is possible
export function reconciledWarning (released: JournalRecord[]): Record<string, any> {
    return (released.length === 0) ? {} : { 'duplicateWarning': released.length + ' earlier matching write(s) with an unknown outcome may already have been executed (since ' + released[0].ts + ') — confirm only if that was checked on the exchange' };
}

export function acknowledgeReconciled (ctx: ServerContext, released: JournalRecord[]): void {
    for (const { intentId, account, exchange, environment, tool, method } of released) {
        ctx.journal.append ({ 'ts': new Date ().toISOString (), 'event': 'reconciled', intentId, account, exchange, environment, tool, method }, true);
    }
}

export function journalRejection (ctx: ServerContext, account: AccountConfig, tool: string, method: string, error: SafetyError, params?: any): void {
    ctx.journal.append ({
        'ts': new Date ().toISOString (),
        'intentId': crypto.randomUUID (),
        'event': 'rejected',
        'account': account.name,
        'exchange': account.exchange,
        'environment': accountEnvironment (account),
        tool,
        method,
        params,
        'error': { 'code': error.code, 'message': error.message },
    });
}

function summarizeOutcome (result: any): Record<string, any> {
    if (result === null || typeof result !== 'object') {
        return { 'value': result };
    }
    if (Array.isArray (result)) {
        return { 'count': result.length };
    }
    return { 'id': result.id, 'status': result.status };
}

// ccxt exchanges that support client order ids read params.clientOrderId in their
// createOrder implementation — the method source is the signal for safe injection
// (blind injection would append an unknown field to the request on exchanges that don't)
export function maybeInjectClientOrderId (exchange: any, params: Record<string, any>): { params: Record<string, any>, clientOrderId?: string } {
    const existing = params['clientOrderId'] ?? params['clientOid'] ?? params['clOrdID'] ?? params['newClientOrderId'];
    if (existing !== undefined) {
        return { params, 'clientOrderId': String (existing) };
    }
    try {
        const source = String (exchange.createOrder);
        if (source.includes ('clientOrderId')) {
            const clientOrderId = 'ccxtmcp-' + crypto.randomUUID ().slice (0, 18);
            return { 'params': { ...params, clientOrderId }, clientOrderId };
        }
    } catch (e) {
        // fall through — no injection
    }
    return { params };
}
