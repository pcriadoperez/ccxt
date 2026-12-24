import { ToolError } from '../../../ts/errors.js';
import type { Envelope } from '../../../ts/format.js';
import { currentCallScope } from '../scope.js';

// HTTP client of the alerts service, for the tools and the events handlers. Answers belong to one
// person, so nothing is cached or shared. A write is never repeated here: the service recognises
// the same rule for the same person, and the model is told to look before it tries again.

export interface ErrorDetails {
    field?: string;
    suggestions?: string[];
    reason?: string;
}

// an error of the service (or of the way to it) with what a model needs to correct the call
export class AlertsApiError extends ToolError {
    details: ErrorDetails;

    constructor (code: string, message: string, options: { retryable?: boolean, hint?: string, retryAfterSeconds?: number, details?: ErrorDetails } = {}) {
        super (code, message, options);
        this.details = options.details ?? {};
    }

    envelope (exchange?: string): Envelope {
        const envelope = super.envelope (exchange);
        const { field, suggestions } = this.details;
        Object.assign (envelope.error as object, (field === undefined) ? {} : { field }, (suggestions === undefined) ? {} : { suggestions });
        return envelope;
    }
}

export interface AlertsClientOptions {
    baseUrl: string;
    apiKey: string;
    timeoutMs: number;
    maxConcurrent: number;
    now?: () => number;
}

export interface CallOptions {
    bearer?: string; // an Alerts ID or a panel pass
    body?: unknown;
    query?: Record<string, string | undefined>;
}

const BREAKER_FAILURES = 5; // in a row
const BREAKER_OPEN_MS = 10000;
export const API = '/alerts/api/v1';

const HINTS: Record<string, string> = {
    'STILL_LOADING': 'the market list of this exchange is still loading: make the same call again after retryAfterSeconds',
    'UNKNOWN_SYMBOL': 'use one of the suggestions, or ask the person which market they mean',
    'LIMIT_REACHED': 'delete something first (show_alerts lists it; paused alerts count too)',
    'NOT_FOUND': 'show_alerts lists the ids that exist',
    'UNAUTHORIZED': 'this Alerts ID is not known: ask the person for the full one (a masked one with "…" does not work). If they have none, create_alert without alertsId makes one',
    'ALERTS_ID_NEEDED': 'ask the person for their Alerts ID (it starts with al_). If they have none, create_alert makes one',
};
const RETRYABLE = new Set ([ 'STILL_LOADING', 'EXCHANGE_BUSY', 'FEED_UNAVAILABLE', 'RATE_LIMITED', 'UNAVAILABLE' ]);

export function apiError (code: string, message?: string, extra: { retryAfterSeconds?: number, details?: ErrorDetails } = {}): AlertsApiError {
    return new AlertsApiError (code, message ?? HINTS[code] ?? code, { 'retryable': RETRYABLE.has (code), 'hint': HINTS[code] ?? '', ...extra });
}

function text (value: unknown): string | undefined {
    return (typeof value === 'string' && value.length > 0) ? value : undefined;
}

export class AlertsClient {
    private options: AlertsClientOptions;
    private now: () => number;
    private running = 0;
    private failures = 0;
    private openUntil = 0;
    private probing = false;

    constructor (options: AlertsClientOptions) {
        this.options = options;
        this.now = options.now ?? Date.now;
    }

    async call<T = any> (method: string, path: string, options: CallOptions = {}): Promise<T> {
        const probe = this.admit ();
        this.running += 1;
        try {
            return await this.send (method, path, options);
        } finally {
            this.running -= 1;
            if (probe) {
                this.probing = false;
            }
        }
    }

    // refuses at once while the service is down or 16 calls already wait for it, so a hung
    // service cannot take the slots market data needs. True when this call is the one probe
    private admit (): boolean {
        const wait = this.openUntil - this.now ();
        if (wait > 0) {
            throw apiError ('UNAVAILABLE', 'Alerts are not available right now. Saved alerts are not lost.', { 'retryAfterSeconds': Math.ceil (wait / 1000) });
        }
        if (this.running >= this.options.maxConcurrent || this.probing) {
            throw apiError ('UNAVAILABLE', 'Too many alert calls at once on this shared server.', { 'retryAfterSeconds': 2 });
        }
        this.probing = this.failures >= BREAKER_FAILURES;
        return this.probing;
    }

    private failed (): void {
        this.failures += 1;
        if (this.failures >= BREAKER_FAILURES) {
            this.openUntil = this.now () + BREAKER_OPEN_MS;
        }
    }

    private async send (method: string, path: string, options: CallOptions): Promise<any> {
        const scope = currentCallScope ();
        const caller = scope?.alerts;
        const url = new URL (path, this.options.baseUrl);
        for (const [ key, value ] of Object.entries (options.query ?? {})) {
            if (value !== undefined) {
                url.searchParams.set (key, value);
            }
        }
        const headers: Record<string, string> = { 'accept': 'application/json', 'x-alerts-service-key': this.options.apiKey };
        if (caller !== undefined) {
            headers['x-alerts-client'] = caller.client;
            headers['x-alerts-client-scope'] = caller.scope;
            headers['x-alerts-client-family'] = caller.family;
            headers['x-alerts-internal-test'] = String (caller.internalTest);
        }
        if (options.bearer !== undefined) {
            headers['authorization'] = 'Bearer ' + options.bearer;
        }
        if (options.body !== undefined) {
            headers['content-type'] = 'application/json';
        }
        const timeout = AbortSignal.timeout (this.options.timeoutMs);
        const signals = (scope === undefined) ? [ timeout ] : [ timeout, scope.signal ];
        let response: Response;
        let payload: any;
        try {
            response = await fetch (url, { method, headers, 'body': (options.body === undefined) ? undefined : JSON.stringify (options.body), 'redirect': 'error', 'signal': AbortSignal.any (signals) });
            const raw = await response.text ();
            payload = (raw.length > 0) ? JSON.parse (raw) : undefined;
        } catch (e) {
            // the caller going away, or its own deadline, says nothing about the service
            if (timeout.aborted || scope?.signal.aborted !== true) {
                this.failed ();
            }
            const late = timeout.aborted || scope?.signal.aborted === true;
            const what = late ? 'The alerts service did not answer in time.' : 'The alerts service cannot be reached.';
            const changes = method !== 'GET' && path.startsWith (API) && !path.endsWith ('/preview');
            const doubt = changes ? ' The change may have been saved: look with show_alerts before trying again.' : '';
            throw apiError ('UNAVAILABLE', what + doubt, { 'retryAfterSeconds': 5 });
        }
        if (response.status >= 500) {
            this.failed ();
        } else {
            this.failures = 0;
        }
        if (response.ok) {
            return payload;
        }
        const error = payload?.error ?? {};
        throw apiError (text (error.code) ?? 'UNAVAILABLE', text (error.message) ?? 'The alerts service answered with an error.', {
            'retryAfterSeconds': (typeof error.retryAfterSeconds === 'number') ? error.retryAfterSeconds : undefined,
            'details': { 'field': text (error.field), 'suggestions': Array.isArray (error.suggestions) ? error.suggestions.map (String) : undefined, 'reason': text (error.reason) },
        });
    }
}
