import crypto from 'crypto';
import type { ServerContext, AccountConfig } from '../types.js';
import { accountEnvironment } from '../types.js';
import { toErrorEnvelope } from '../errors.js';
import type { Envelope } from '../format.js';
import { SafetyError } from '../safety.js';

export interface WriteCall {
    account: AccountConfig;
    tool: string;
    method: string;
    params?: any;
    computed?: Record<string, any>;
    clientOrderId?: string;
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
    ctx.journal.append ({ ...base, 'event': 'intent', 'params': call.params, 'computed': call.computed, 'clientOrderId': call.clientOrderId }, true);
    try {
        const result = await fn ();
        ctx.journal.append ({ ...base, 'ts': new Date ().toISOString (), 'event': 'result', 'outcome': summarizeOutcome (result), 'clientOrderId': call.clientOrderId });
        return { result, intentId };
    } catch (error: any) {
        ctx.journal.append ({ ...base, 'ts': new Date ().toISOString (), 'event': 'error', 'error': { 'message': String (error?.message ?? error) }, 'clientOrderId': call.clientOrderId });
        return {
            'error': toErrorEnvelope (error, {
                'exchange': call.account.exchange,
                'account': call.account.name,
                'tool': call.tool,
                'mutating': true,
                'clientOrderId': call.clientOrderId,
            }),
            // the original exception, for callers (execute_route) that must rethrow it so the
            // caller's own error-class logic (e.g. OrderRouter's outcome-unknown test) still works
            'cause': error,
            intentId,
        };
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

// The client order id the caller chose, for the journal and the reconcile hint. The server never
// makes one up: ccxt generates the id itself, with the broker prefix that tells the exchange the
// order comes from ccxt, and only does so when params carries none
export function callerClientOrderId (params: Record<string, any> = {}): string | undefined {
    const id = params['clientOrderId'] ?? params['clientOid'] ?? params['clOrdID'] ?? params['newClientOrderId'];
    return (id === undefined) ? undefined : String (id);
}
