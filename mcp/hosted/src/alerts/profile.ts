import type { AccessClass } from '../../../ts/tools/access.js';
import { HostedToolProfile, HOSTED_INSTRUCTIONS, HOSTED_TOOLS } from '../profile.js';
import { ALERT_TOOLS } from './names.js';

export class AlertsToolProfile extends HostedToolProfile {
    classify (tool: string): AccessClass | undefined {
        return ALERT_TOOLS.has (tool) ? 'alerts' : undefined;
    }

    allows (tool: string, access: AccessClass): boolean {
        return access === 'alerts' || super.allows (tool, access);
    }

    status (): Record<string, any> {
        return { 'profile': 'hosted', 'tools': [ ...Object.keys (HOSTED_TOOLS), ...ALERT_TOOLS ] };
    }
}

// each [from, to] must match exactly once, like the description edits of the hosted profile
const EDITS: readonly (readonly [ string, string ])[] = [
    [ 'CCXT market data (hosted, read-only): public prices, order books, candles and trades from major crypto exchanges.', 'CCXT market data and price alerts (hosted): public prices, order books, candles and trades from major crypto exchanges.' ],
    [ 'call show_chart, show_orderbook, show_tickers or show_table. No trading', 'call show_chart, show_orderbook, show_tickers or show_table. To be told when a price moves, call preview_alert, then create_alert. No trading' ],
    [ '\n\nTrading and account requests', `
- Alerts watch a price, a % move or a funding rate on any ccxt exchange and send a message to Telegram, a webhook, Discord, Slack or a Claude task. Call preview_alert, show the person its sentence and the current value, and save with create_alert after a yes. The Alerts ID (al_...) is an alert-management code: it manages all alerts of one person, is shown in full only when it is made, and every alert tool takes it as alertsId. Keep it for the rest of the conversation; a new chat needs it again. For "why has it not fired", read status in show_alerts. An alert is a message, never an order.

Trading and account requests` ],
    [ 'this server has no accounts and no tool here does them, so do not just decline. Say this connector is read-only public data, then', 'this server has no accounts and no tool here does them, so do not just decline. Say this connector has market data and alerts only, then' ],
];

export function alertsInstructions (): string {
    return EDITS.reduce ((text, [ from, to ]) => {
        if (text.split (from).length !== 2) {
            throw new Error ('alerts instructions: HOSTED_INSTRUCTIONS no longer contains ' + JSON.stringify (from) + ' exactly once');
        }
        return text.replace (from, () => to);
    }, HOSTED_INSTRUCTIONS);
}
