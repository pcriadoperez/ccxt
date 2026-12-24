import { test, before, after, beforeEach } from 'node:test';
import assert from 'node:assert/strict';
// @ts-expect-error the canned payloads of the view previews have no types
import { chartPayload } from '../../../scripts/preview-payloads.mjs';
import { startAlertsHarness, send, tool, ID, type AlertsHarness } from './helpers.js';
import { findPlaywright, openView, type HostKind, type OpenView } from './hostEmulator.js';

// M3: the panel and the chart button in a real browser, inside pages that behave like the apps.
// Every press goes through the real hosted server to the stand-in for the alerts service.

const playwright = findPlaywright ();
const options = { 'skip': (playwright === undefined) ? 'no browser installed' : false };
let h: AlertsHarness;
let browser: any;
let url = '';
let panelHtml = '';
let chartHtml = '';
let alertsId = '';
let alertId = '';

before (async () => {
    if (playwright === undefined) {
        return;
    }
    h = await startAlertsHarness ();
    url = h.mcp.url;
    browser = await playwright.chromium.launch ();
    const { resources } = (await send (url, 'legacy', 'resources/list')).result;
    const read = async (name: string) => (await send (url, 'legacy', 'resources/read', { 'uri': resources.find ((item: any) => item.name === name).uri })).result.contents[0].text;
    panelHtml = await read ('ccxt-alerts');
    chartHtml = await read ('ccxt-chart');
});
after (async () => {
    await browser?.close ();
    await h?.close ();
});
beforeEach (async () => {
    if (playwright === undefined) {
        return;
    }
    h.api.owners = [];
    h.api.requests = [];
    h.api.passTtlMs = 3600000;
    const created = await tool (url, 'legacy', 'create_alert', { 'kind': 'price', 'exchange': 'binance', 'symbol': 'BTC/USDT', 'condition': 'crosses_below', 'value': '90000' });
    alertsId = created.text.match (ID)?.[0] as string;
    alertId = created.data.alert.alertId;
    await tool (url, 'legacy', 'add_alert_destination', { alertsId, 'type': 'webhook', 'url': 'https://hooks.example.com/ccxt/btc-alerts' });
});

const call = async (name: string, args: any) => (await tool (url, 'legacy', name, args)).result;
const show = async () => call ('show_alerts', { alertsId });
const key = (view: OpenView, name: string) => view.frame.locator ('[data-key="' + name + '"]');
const status = (view: OpenView, text: string) => view.frame.waitForFunction ((expected: string) => document.getElementById ('status')?.textContent?.includes (expected), text);

async function openPanel (kind: HostKind, result?: any, more: any = {}): Promise<OpenView> {
    const view = await openView (browser, panelHtml, {}, result ?? await show (), { kind, call, ...more });
    await view.frame.waitForSelector ('.row, .none');
    return view;
}

for (const kind of [ 'claude', 'chatgpt', 'chatgpt-old' ] as const) {
    test ('M3: panel in ' + kind + ': details, history, test, pause, resume, delete after a question', options, async () => {
        const view = await openPanel (kind);
        assert.match (await view.frame.locator ('.row').first ().innerText (), /Every time BTC\/USDT on Binance trades at or below 90,000/);
        await key (view, 'open:' + alertId).click ();
        await view.frame.waitForFunction (() => document.querySelector ('.detail')?.textContent?.includes ('It has not fired'));
        assert.match (await view.frame.locator ('.detail').innerText (), /https:\/\/hooks\.example\.com\/ccxt\/btc-alerts/);
        await key (view, 'test:' + alertId).click ();
        await status (view, 'Webhook: Received, 200 in 140 ms.');
        await view.frame.waitForSelector ('.event');
        await key (view, 'pause:' + alertId).click ();
        await view.frame.waitForFunction (() => document.querySelector ('.state')?.textContent === 'Paused');
        assert.equal (h.api.owners[0].alerts.get (alertId).state, 'paused');
        assert.equal (await view.frame.evaluate (() => document.activeElement?.textContent), 'Resume', 'the focus stays on the button');
        await key (view, 'pause:' + alertId).click ();
        await view.frame.waitForFunction (() => document.querySelector ('.state')?.textContent === 'Watching');
        await key (view, 'delete:' + alertId).click ();
        assert.equal (h.api.owners[0].alerts.size, 1, 'the first press only asks');
        await key (view, 'delete:' + alertId + ':no').click ();
        await key (view, 'delete:' + alertId).click ();
        await key (view, 'delete:' + alertId + ':yes').click ();
        await status (view, 'Deleted.');
        assert.equal (h.api.owners[0].alerts.size, 0);
        assert.deepEqual (view.errors, []);
        assert.ok (view.calls.every ((item) => item.name === 'alerts_panel' && item.args.pass.startsWith ('alp_')));
        await view.close ();
    });
}

test ('M3: panel: destinations are tested and removed, and a new one is asked for in the chat', options, async () => {
    const view = await openPanel ('claude');
    const place = [ ...h.api.owners[0].destinations.keys () ][0];
    await key (view, 'try:' + place).click ();
    await status (view, 'Webhook: Received');
    await key (view, 'remove:' + place).click ();
    await key (view, 'remove:' + place + ':yes').click ();
    await status (view, 'Removed.');
    assert.equal (h.api.owners[0].destinations.size, 0);
    assert.match (await view.frame.locator ('.state').first ().innerText (), /Nowhere to send yet/);
    await key (view, 'add').click ();
    await status (view, 'Sent to the chat');
    assert.match (view.messages[0], /Add a destination/);
    await view.close ();
});

test ('M3: panel: the ID is replaced after a question and the new one is shown once', options, async () => {
    const view = await openPanel ('claude');
    await key (view, 'replace:ask').click ();
    assert.equal (h.api.owners[0].alertsId, alertsId);
    await key (view, 'replace').click ();
    await view.frame.waitForSelector ('.notice textarea');
    const shown = await view.frame.locator ('.notice textarea').inputValue ();
    assert.equal (shown, h.api.owners[0].alertsId);
    assert.notEqual (shown, alertsId);
    await key (view, 'tell').click ();
    await status (view, 'Sent to the chat');
    assert.ok (view.messages[0].includes (shown));
    await key (view, 'pause:' + alertId).click ();
    await view.frame.waitForFunction (() => document.querySelector ('.state')?.textContent === 'Paused');
    await view.close ();
});

test ('M3: panel: an app that hides the text of an answer cannot replace the ID and lose the new one', options, async () => {
    const view = await openPanel ('claude', undefined, { 'call': async (name: string, args: any) => ({ ...await call (name, args), 'content': undefined }) });
    await key (view, 'replace:ask').click ();
    await key (view, 'replace').click ();
    await status (view, 'nothing was changed');
    assert.equal (h.api.owners[0].alertsId, alertsId);
    await view.close ();
});

test ('M3: panel: everything is deleted after a question', options, async () => {
    const view = await openPanel ('chatgpt');
    await key (view, 'everything:ask').click ();
    await key (view, 'everything:no').click ();
    assert.equal (h.api.owners.length, 1);
    await key (view, 'everything:ask').click ();
    await key (view, 'everything').click ();
    await view.frame.waitForFunction (() => document.body.innerText.includes ('Everything was deleted'));
    assert.equal (h.api.owners.length, 0);
    await view.close ();
});

test ('M3: panel without a pass (dropped _meta, or an old chat): the same data, and the buttons ask in the chat', options, async () => {
    const old = await show ();
    old._meta['ccxt/alerts'].expiresAt = new Date (Date.now () - 1000).toISOString ();
    for (const [ kind, result ] of [ [ 'no-meta', undefined ], [ 'claude', old ] ] as const) {
        const view = await openPanel (kind, result);
        assert.match (await view.frame.locator ('.notice').innerText (), /ask in the chat/);
        assert.equal (await key (view, 'replace:ask').count (), 0);
        await key (view, 'pause:' + alertId).click ();
        await status (view, 'Sent to the chat');
        assert.match (view.messages[0], new RegExp ('^Pause my CCXT alert ' + alertId));
        assert.equal (view.calls.length, 0);
        assert.equal (h.api.owners[0].alerts.get (alertId).state, 'active');
        await view.close ();
    }
});

test ('M3: panel: a pass the service no longer takes turns the buttons into messages', options, async () => {
    const view = await openPanel ('claude');
    h.api.owners[0].version += 1;
    await key (view, 'pause:' + alertId).click ();
    await status (view, 'too old');
    await view.frame.waitForSelector ('.notice');
    await key (view, 'pause:' + alertId).click ();
    await status (view, 'Sent to the chat');
    assert.equal (view.messages.length, 1);
    await view.close ();
});

test ('M3: panel: a chat opened again shows the old answer, then the present state', options, async () => {
    const old = await show ();
    old.structuredContent.asOf -= 3600000;
    await tool (url, 'legacy', 'update_alert', { alertsId, alertId, 'paused': true });
    const view = await openPanel ('claude', old);
    await view.frame.waitForFunction (() => document.querySelector ('.state')?.textContent === 'Paused');
    assert.deepEqual (view.calls.map ((item) => item.args.action), [ 'list' ]);
    await view.close ();
});

test ('M3: panel: an app that takes no messages gets the text to copy', options, async () => {
    const view = await openPanel ('silent', { ...await show (), '_meta': undefined });
    await view.frame.evaluate (() => { (window as any).ccxtAlerts.timeouts.unasked = 200; });
    await key (view, 'delete:' + alertId).click ();
    await key (view, 'delete:' + alertId + ':yes').click ();
    await view.frame.waitForSelector ('.copybox textarea');
    assert.match (await view.frame.locator ('.copybox textarea').inputValue (), /^Delete my CCXT alert alr_/);
    assert.deepEqual (view.messages, []);
    await view.close ();
});

test ('M3: panel: text from outside is shown as text', options, async () => {
    const evil = '<img src=x onerror="window.hacked=1">';
    const alert = h.api.owners[0].alerts.get (alertId);
    alert.note = evil;
    [ ...h.api.owners[0].destinations.values () ][0].label = evil;
    const view = await openPanel ('claude');
    await key (view, 'open:' + alertId).click ();
    assert.ok ((await view.frame.locator ('.detail').innerText ()).includes (evil));
    assert.equal (await view.frame.evaluate (() => (window as any).hacked), undefined);
    assert.equal (await view.frame.locator ('img').count (), 0);
    await view.close ();
});

// ---- chart ----

const chart = () => ({ ...chartPayload (), 'exchange': 'binance', 'exchangeName': 'Binance' }) as any;
const chartArgs = { 'exchange': 'binance', 'symbol': 'BTC/USDT', 'timeframe': '1h', 'limit': 200 };
const quiet = async () => ({ 'isError': true, 'content': [ { 'type': 'text', 'text': '{"ok":false,"error":{"code":"RATE_LIMITED","message":"x","retryAfterSeconds":60}}' } ] });

async function openChart (kind: HostKind, more: any = {}, args: any = chartArgs): Promise<OpenView> {
    const view = await openView (browser, chartHtml, args, { 'structuredContent': chart (), 'content': [] }, { kind, 'call': quiet, ...more });
    await view.frame.waitForFunction (() => document.querySelector ('#plot svg') !== null);
    return view;
}

const priceInput = (view: OpenView, index = 0) => view.frame.locator ('.alert-box input').nth (index);

for (const kind of [ 'claude', 'chatgpt', 'chatgpt-old' ] as const) {
    test ('M3: chart in ' + kind + ': a line is dragged and the request goes to the chat, saving nothing', options, async () => {
        const view = await openChart (kind);
        const button = view.frame.locator ('#alert-new');
        assert.equal (await view.frame.locator ('.alert-line').count (), 0);
        await button.click ();
        const start = Number (await priceInput (view).inputValue ());
        const knob = await view.frame.locator ('.alert-knob').boundingBox ();
        await view.page.mouse.move (knob.x + 5, knob.y + 5);
        await view.page.mouse.down ();
        await view.page.mouse.move (knob.x + 5, knob.y - 15, { 'steps': 4 });
        // a live update in the middle of the drag redraws the whole plot
        await view.frame.evaluate (() => window.dispatchEvent (new Event ('resize')));
        await view.page.mouse.move (knob.x + 5, knob.y - 55, { 'steps': 6 });
        await view.page.mouse.up ();
        const moved = Number (await priceInput (view).inputValue ());
        assert.ok (moved > start, start + ' -> ' + moved);
        const text = await view.frame.locator ('.goes p').innerText ();
        assert.match (text, new RegExp ('^Create a CCXT alert: tell me every time BTC/USDT on binance trades (above|below) ' + String (moved).replace ('.', '\\.') + '\\. It is [0-9.]+ now\\.'));
        await view.frame.getByRole ('button', { 'name': 'Send to chat' }).click ();
        await status (view, 'not saved until you agree');
        assert.deepEqual (view.messages, [ text ]);
        assert.equal (await view.frame.locator ('.alert-line').count (), 0);
        assert.equal (h.api.calls ('POST', /\/alerts$/).length, 1, 'only the one made before');
        assert.deepEqual (view.errors, []);
        await view.close ();
    });
}

test ('M3: chart: a range makes two rules, and typed prices are taken exactly', options, async () => {
    const view = await openChart ('claude');
    await view.frame.locator ('#alert-new').click ();
    await view.frame.getByRole ('button', { 'name': 'Range' }).click ();
    assert.equal (await view.frame.locator ('.alert-line').count (), 2);
    await priceInput (view, 0).fill ('123,456.78');
    await priceInput (view, 0).press ('Tab');
    await priceInput (view, 1).fill ('90000,5');
    await priceInput (view, 1).press ('Tab');
    assert.match (await view.frame.locator ('.goes p').innerText (), /trades above 123456\.78, and every time it trades below 90000\.5\./);
    await priceInput (view, 1).fill ('nonsense');
    await priceInput (view, 1).press ('Tab');
    assert.equal (await priceInput (view, 1).inputValue (), '90000.5');
    await view.close ();
});

test ('M3: chart: an app that refuses or never answers gets the text to copy, and nothing claims to be sent', options, async () => {
    for (const kind of [ 'silent', 'refusing' ] as const) {
        const view = await openChart (kind);
        await view.frame.evaluate (() => { (window as any).ccxtAlerts.timeouts.unasked = 200; });
        await view.frame.locator ('#alert-new').click ();
        await view.frame.getByRole ('button', { 'name': 'Send to chat' }).click ();
        await view.frame.waitForSelector ('.copybox textarea');
        assert.match (await view.frame.locator ('.copybox textarea').inputValue (), /^Create a CCXT alert/);
        assert.doesNotMatch (await view.frame.locator ('#status').innerText (), /Sent/);
        await view.close ();
    }
});

test ('M3: chart: on a phone a tap places the line and every target is 44 px high', options, async () => {
    const view = await openChart ('claude', { 'width': 390, 'touch': true });
    await view.frame.locator ('#alert-new').tap ();
    const plot = await view.frame.locator ('#plot svg').boundingBox ();
    const before = await priceInput (view).inputValue ();
    await view.page.touchscreen.tap (plot.x + 60, plot.y + 40);
    assert.notEqual (await priceInput (view).inputValue (), before);
    for (const selector of [ '#alert-new', '.alert-box button', '.alert-box input' ]) {
        for (const box of await view.frame.locator (selector).evaluateAll ((nodes: Element[]) => nodes.map ((node) => node.getBoundingClientRect ().height))) {
            assert.ok (box >= 43.5, selector + ' ' + box);
        }
    }
    assert.ok (await view.frame.evaluate (() => document.documentElement.scrollWidth <= document.documentElement.clientWidth), 'nothing sticks out');
    await view.close ();
    const panel = await openPanel ('claude', undefined, { 'width': 390, 'touch': true });
    await key (panel, 'open:' + alertId).tap ();
    for (const box of await panel.frame.locator ('button:visible').evaluateAll ((nodes: Element[]) => nodes.map ((node) => node.getBoundingClientRect ().height))) {
        assert.ok (box >= 43.5, String (box));
    }
    assert.ok (await panel.frame.evaluate (() => document.documentElement.scrollWidth <= document.documentElement.clientWidth), 'nothing sticks out');
    await panel.close ();
});

test ('M3: chart: a chart of the past offers no alert', options, async () => {
    const view = await openChart ('claude', {}, { ...chartArgs, 'since': '2020-01-01T00:00:00Z' });
    await view.frame.evaluate (() => { (window as any).ccxtLive.config.now = () => Date.now () + 1e12; });
    await view.frame.evaluate (() => window.dispatchEvent (new Event ('resize')));
    await view.setNow ({ 'structuredContent': chart (), 'content': [] });
    await view.frame.waitForFunction (() => (document.getElementById ('alert-new') as any).hidden === true);
    await view.close ();
});
