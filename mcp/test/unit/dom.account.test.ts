import { test } from 'node:test';
import assert from 'node:assert/strict';
import { DOM_SKIP, firstColumn, openViewWith, rowsOf, visibleText } from '../helpers/dom.js';
import type { Host } from '../helpers/dom.js';
// @ts-ignore — plain .mjs shared with the preview script, no type declarations
import { balancePayload, ordersPayload, positionsPayload, order } from '../../scripts/preview-payloads.mjs';

// The account views (balance.html, orders.html, positions.html) EXECUTED with the preview's
// canned payloads, through the fake host of test/helpers/dom.ts. dom.views.test.ts runs them
// through the checks every table view gets (sorting, readout, hostile and broken payloads);
// this file checks what only they do. No layout here: text and structure only.

function assertClean (host: Host, label: string): void {
    const text = visibleText (host.document.body);
    const leak = /NaN|undefined|Infinity|\[object |\bnull\b/.exec (text);
    assert.ok (leak === null, label + ': "' + leak?.[0] + '" in the page');
    assert.deepEqual (host.errors, [], label + ': script errors');
}

const cellsOf = (row: any): string[] => Array.from (row.cells).map ((cell: any) => cell.textContent.trim ());
const byFirst = (document: any, first: string): any => rowsOf (document).find ((row: any) => row.cells[0].textContent.trim () === first);

test ('view balance: heading, LIVE badge, estimated total and the notes about it', { 'skip': DOM_SKIP }, async () => {
    const host = await openViewWith ('balance', { 'account': 'main' }, balancePayload ('live'));
    try {
        const document = host.document;
        assert.equal (document.getElementById ('heading').textContent, 'Balance');
        assert.equal (document.getElementById ('venue').textContent, 'Binance');
        assert.equal (document.getElementById ('account').textContent, 'main');
        const env = document.getElementById ('env');
        assert.equal (env.hidden, false);
        assert.equal (env.textContent, 'LIVE');
        assert.equal (env.className, 'env real', 'never the live-mode indicator class of shared.css');
        assert.equal (env.title, 'Live account: real funds');
        assert.equal (document.getElementById ('figure').textContent, '≈ 94,893.99 USDT');
        assert.equal (document.getElementById ('context').textContent, 'partial value · 8 of 10 assets priced');
        assert.equal (document.getElementById ('asof').textContent, 'as of Nov 23, 2026, 12:00 PM');
        const note = document.getElementById ('note').textContent;
        assert.match (note, /412 zero balances hidden/);
        assert.match (note, /2 assets without a USDT price are not in the total/);
        assert.match (note, /USD counted 1:1 with USDT/);
        // the value column names its currency once, in the header
        assert.match (document.querySelectorAll ('thead th')[4].textContent, /Value\s*USDT/);
        // amounts the exchange did not report are shown as missing, never as 0
        const xrp = byFirst (document, 'XRP');
        assert.deepEqual (cellsOf (xrp).slice (0, 4), [ 'XRP', '–', '–', '250' ]);
        assert.ok (xrp.cells[1].classList.contains ('missing') && xrp.cells[2].classList.contains ('missing'));
        // and so is a value the server could not estimate
        const mog = byFirst (document, '1000000MOGCOINLONGNAME');
        assert.equal (mog.cells[4].textContent, '–');
        assert.ok (mog.cells[4].classList.contains ('missing'));
        // the readout of a holding counted at par says so
        byFirst (document, 'USD').focus ();
        assert.match (document.getElementById ('readout').textContent, /Price 1\.00 USDT \(assumed 1:1\)/);
        assertClean (host, 'balance live');
    } finally {
        await host.close ();
    }
    const practice = await openViewWith ('balance', { 'account': 'testnet' }, balancePayload ('sandbox'));
    try {
        const document = practice.document;
        const env = document.getElementById ('env');
        assert.equal (env.textContent, 'TESTNET');
        assert.equal (env.className, 'env', 'a practice account is never styled as live');
        assert.equal (document.getElementById ('figure').textContent, '4 assets');
        assert.equal (document.getElementById ('context').textContent, 'no valuation available');
        assert.equal (document.getElementById ('asof').textContent, '', 'no timestamp from the exchange: none is shown');
        // no valuation at all: the value column names no currency
        assert.doesNotMatch (document.querySelectorAll ('thead th')[4].textContent, /USDT/);
        assert.deepEqual (cellsOf (byFirst (document, 'USDC')).slice (0, 4), [ 'USDC', '–', '0', '0' ]);
        assert.equal (document.getElementById ('search').hidden, true, 'four rows need no search');
        assertClean (practice, 'balance sandbox');
    } finally {
        await practice.close ();
    }
});

test ('view orders: sides carry an arrow and a word, a market order has no price, missing fields stay missing', { 'skip': DOM_SKIP }, async () => {
    const host = await openViewWith ('orders', { 'account': 'testnet', 'status': 'all' }, ordersPayload ('sandbox', 'all'));
    try {
        const document = host.document;
        assert.equal (document.getElementById ('heading').textContent, 'Orders');
        assert.equal (document.getElementById ('asof').textContent, '9 orders');
        const sell = rowsOf (document)[0].querySelector ('.delta');
        assert.equal (sell.textContent, '▼ Sell');
        assert.ok (sell.classList.contains ('down'));
        const buy = rowsOf (document)[2].querySelector ('.delta');
        assert.equal (buy.textContent, '▲ Buy');
        assert.ok (buy.classList.contains ('up'));
        const stop = rowsOf (document).find ((row: any) => row.textContent.includes ('ETH/USDT:USDT'));
        assert.match (stop.textContent, /market\s*trigger 3,050\.00/);
        // the sparse row: nothing but id, symbol, side and status
        const sparse = rowsOf (document).at (-1);
        assert.deepEqual (cellsOf (sparse), [ '–', 'XRP/USDT', '▲ Buy', '–', '–', '–', '–', 'Canceled' ]);
        assert.match (document.getElementById ('note').textContent, /reached its limit, so more orders may exist/);
        assertClean (host, 'orders all');
    } finally {
        await host.close ();
    }
});

test ('view orders: an empty list says so, and Refresh re-sends the original arguments', { 'skip': DOM_SKIP }, async () => {
    const args = { 'account': 'main', 'symbol': 'LTC/USDT' };
    const host = await openViewWith ('orders', args, ordersPayload ('live', 'open', 'LTC/USDT'));
    try {
        const document = host.document;
        assert.equal (rowsOf (document).length, 0);
        assert.equal (document.querySelector ('#board .empty').textContent, 'No open orders for LTC/USDT.');
        assert.equal (document.getElementById ('heading').textContent, 'Open orders · LTC/USDT');
        assert.equal (document.getElementById ('readout').hidden, true);
        assertClean (host, 'orders empty');
        document.getElementById ('refresh').click ();
        await host.settle ();
        const call = host.requests ('tools/call')[0];
        assert.deepEqual (call.params, { 'name': 'show_orders', 'arguments': args });
        await host.respond (call, { 'content': [], 'structuredContent': ordersPayload ('live', 'open') });
        assert.equal (rowsOf (document).length, ordersPayload ('live', 'open').orders.length);
        assert.equal (document.getElementById ('status').textContent, '');
        assertClean (host, 'orders after refresh');
    } finally {
        await host.close ();
    }
});

test ('view orders: a long list gets a search box and 25-row pages, as show_table does', { 'skip': DOM_SKIP }, async () => {
    const payload = ordersPayload ('live', 'all');
    payload.orders = Array.from ({ 'length': 60 }, (_, i) => order ('id-' + i, i, (i % 2) ? 'ETH/USDT' : 'BTC/USDT', 'limit', (i % 3) ? 'buy' : 'sell', 100 + i, 1, 0, 'open'));
    const host = await openViewWith ('orders', { 'account': 'main', 'status': 'all' }, payload);
    try {
        const document = host.document;
        const search = document.getElementById ('search');
        assert.equal (search.hidden, false);
        assert.equal (rowsOf (document).length, 25);
        assert.equal (document.getElementById ('pager').hidden, false);
        assert.equal (document.getElementById ('range').textContent, '1–25 of 60');
        assert.equal (document.getElementById ('previous').disabled, true);
        document.getElementById ('next').click ();
        assert.equal (document.getElementById ('range').textContent, '26–50 of 60');
        assert.equal (rowsOf (document).length, 25);
        document.getElementById ('next').click ();
        assert.equal (rowsOf (document).length, 10);
        assert.equal (document.getElementById ('next').disabled, true);
        // a sort starts over on the first page
        document.querySelectorAll ('thead button')[4].click ();
        assert.equal (document.getElementById ('range').textContent, '1–25 of 60');
        // the search reads symbol, side, type, status and the ids
        search.value = 'eth sell';
        search.dispatchEvent (new host.window.Event ('input'));
        const shown = rowsOf (document);
        assert.equal (shown.length, 10);
        assert.ok (shown.every ((row: any) => /ETH\/USDT/.test (row.textContent) && /Sell/.test (row.textContent)));
        assert.equal (document.getElementById ('pager').hidden, true, 'one page of matches needs no pager');
        // the readout follows the row a search left on screen
        shown[0].focus ();
        assert.match (document.getElementById ('readout').textContent, /^ETH\/USDT/);
        search.value = 'id-59';
        search.dispatchEvent (new host.window.Event ('input'));
        assert.deepEqual (rowsOf (document).map ((row: any) => row.querySelector ('th').textContent.trim ()), [ 'ETH/USDT' ]);
        search.value = 'nothing like it';
        search.dispatchEvent (new host.window.Event ('input'));
        assert.equal (rowsOf (document).length, 0);
        assert.equal (document.getElementById ('pager').hidden, false);
        assert.equal (document.getElementById ('range').textContent, 'No rows match the search.');
        assertClean (host, 'orders searched');
    } finally {
        await host.close ();
    }
});

test ('view positions: PnL per settle currency with arrows and signs, never added across currencies', { 'skip': DOM_SKIP }, async () => {
    const host = await openViewWith ('positions', { 'account': 'main' }, positionsPayload ('live', 'mixed'));
    try {
        const document = host.document;
        const figure = document.getElementById ('figure');
        assert.ok (figure.classList.contains ('multi'));
        const totals = Array.from (figure.children).map ((node: any) => [ node.textContent, node.className ]);
        assert.deepEqual (totals, [ [ '▲ +233.33 USDT', 'up' ], [ '▼ −0.0213 BTC', 'down' ] ]);
        assert.match (document.getElementById ('note').textContent, /not added up/);
        const long = byFirst (document, 'BTC/USDT:USDT');
        assert.equal (long.cells[1].textContent, '▲ Long');
        assert.match (long.cells[6].textContent, /^▲ \+762\.53/);
        const short = byFirst (document, 'ETH/USDT:USDT');
        assert.equal (short.cells[1].textContent, '▼ Short');
        assert.match (short.cells[6].textContent, /^▼ −529\.80/);
        assertClean (host, 'positions mixed');
    } finally {
        await host.close ();
    }
    // a currency in which a position reports no PnL gets no total, and is named as such
    const sparse = await openViewWith ('positions', { 'account': 'main' }, positionsPayload ('live'));
    try {
        const document = sparse.document;
        assert.match (document.getElementById ('figure').textContent, /– USDT/);
        assert.match (document.getElementById ('note').textContent, /No USDT total: not every position reports its PnL/);
        assert.deepEqual (cellsOf (byFirst (document, 'SOL/USDT:USDT')).slice (2), [ '30', '181.40', '–', '–', '–', '–' ]);
        // the inspected row shows entry, mark and liquidation on one price scale
        byFirst (document, 'ETH/USDT:USDT').focus ();
        assert.ok (document.querySelector ('#readout .track') !== null);
        assert.match (document.getElementById ('readout').textContent, /To liquidation 14\.57%/);
        assertClean (sparse, 'positions');
    } finally {
        await sparse.close ();
    }
    // one position: one signed total
    const single = await openViewWith ('positions', { 'account': 'testnet' }, positionsPayload ('sandbox'));
    try {
        const figure = single.document.getElementById ('figure');
        assert.equal (figure.textContent, '▼ −759.90 USDT');
        assert.ok (figure.classList.contains ('down'));
        assert.equal (single.document.getElementById ('env').textContent, 'TESTNET');
        assertClean (single, 'positions sandbox');
    } finally {
        await single.close ();
    }
});

test ('account views: the arguments of the original call are what Refresh sends — an account name, nothing else', { 'skip': DOM_SKIP }, async () => {
    for (const [ view, tool, args, payload ] of [
        [ 'balance', 'show_balance', { 'account': 'main', 'nonzeroOnly': false }, balancePayload ('live') ],
        [ 'positions', 'show_positions', { 'account': 'main', 'symbols': [ 'BTC/USDT:USDT' ] }, positionsPayload ('live') ],
    ] as [ string, string, Record<string, any>, any ][]) {
        const host = await openViewWith (view, args, payload);
        try {
            const before = firstColumn (host.document);
            host.document.getElementById ('refresh').click ();
            await host.settle ();
            const call = host.requests ('tools/call')[0];
            assert.deepEqual (call.params, { 'name': tool, 'arguments': args }, view);
            await host.respond (call, { 'content': [], 'structuredContent': payload });
            assert.deepEqual (firstColumn (host.document), before, view);
            assertClean (host, view + ' after refresh');
        } finally {
            await host.close ();
        }
    }
});
