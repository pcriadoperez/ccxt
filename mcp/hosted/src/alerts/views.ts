import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { renderView, viewUri, VIEW_ANALYTICS_FRAGMENT, type AssetReader, type UiView } from '../../../ts/ui.js';
import { embeddedAssets } from '../views.js';

// The alerts views live in mcp/hosted/ui. The market views in mcp/ts/ui are published with the
// local server and any edit there changes every deployment's tools/list, so the chart gets its
// "Create alert" button here, while it is rendered.

const directory = path.join (path.dirname (fileURLToPath (import.meta.url)), '..', '..', 'ui');
const FILES = new Set ([ 'alerts.html', 'alerts.css', 'alerts-bridge.js', 'chart-alerts.css', 'chart-alerts.js' ]);

function readAlertsAsset (file: string): string {
    const assets = embeddedAssets ();
    return (assets === undefined) ? fs.readFileSync (path.join (directory, file), 'utf8') : assets[file];
}

// [ the line it goes next to, before or after it, what goes there ]
const CHART_INSERTS: readonly (readonly [ string, 'before' | 'after', string ])[] = [
    [ '/* @include shared.css */', 'after', '/* @include chart-alerts.css */' ],
    [ '/* @include live.js */', 'after', '/* @include alerts-bridge.js */' ],
    [ '        host.appendChild (svg);', 'after', '        drawAlertLines ();' ],
    // before the chart connects: a host that already holds the data draws at once
    [ '    app.connect ({', 'before', '/* @include chart-alerts.js */' ],
];
const BEACON_LINE = '\'$lib\': \'ccxt-mcp-view\' }';

function insert (text: string, anchor: string, addition: string, file: string): string {
    if (text.split (anchor).length !== 2) {
        throw new Error (file + ' does not contain ' + JSON.stringify (anchor) + ' exactly once: update mcp/hosted/src/alerts/views.ts');
    }
    return text.replace (anchor, () => addition);
}

export interface AlertsReaderOptions {
    button: boolean; // the chart's "Create alert" button
    internalTest: boolean; // marks the views' own analytics events
}

export function withAlerts (read: AssetReader, options: AlertsReaderOptions): AssetReader {
    return (file) => {
        if (FILES.has (file)) {
            return readAlertsAsset (file);
        }
        const text = read (file);
        if (file === 'chart.html' && options.button) {
            return CHART_INSERTS.reduce ((out, [ anchor, where, addition ]) => insert (out, anchor, (where === 'after') ? anchor + '\n' + addition : addition + '\n' + anchor, file), text);
        }
        if (file === VIEW_ANALYTICS_FRAGMENT && options.internalTest) {
            return insert (text, BEACON_LINE, BEACON_LINE.replace (' }', ', internal_test: true }'), file);
        }
        return text;
    };
}

export function alertsPanelView (read: AssetReader): UiView {
    const html = renderView ('alerts.html', read);
    return { 'name': 'ccxt-alerts', 'slug': 'alerts', 'file': 'alerts.html', 'title': 'CCXT alerts', 'description': 'Panel to manage alerts, opened by show_alerts and create_alert', html, 'uri': viewUri ('alerts', html) };
}
