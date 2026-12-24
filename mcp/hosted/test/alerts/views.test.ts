import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readUiAsset, renderView, withViewAnalytics } from '../../../ts/ui.js';
import { alertsPanelView, withAlerts } from '../../src/alerts/views.js';

const both = { 'button': true, 'internalTest': false };

test ('M3 views: the panel and the chart with its button are whole documents that load nothing from outside', () => {
    const read = withAlerts (readUiAsset, both);
    const panel = alertsPanelView (read);
    assert.match (panel.uri, /^ui:\/\/ccxt\/alerts\.[0-9a-f]{12}\.html$/);
    for (const html of [ panel.html, renderView ('chart.html', read) ]) {
        assert.doesNotMatch (html, /@include/);
        assert.doesNotMatch (html, /<(?:script|link|img)[^>]+(?:src|href)=/);
        for (const script of html.matchAll (/<script>([\s\S]*?)<\/script>/g)) {
            assert.doesNotThrow (() => new Function (script[1]));
        }
    }
});

test ('M3 views: the other views, and the chart without the button, stay exactly as they are', () => {
    const read = withAlerts (readUiAsset, both);
    for (const file of [ 'orderbook.html', 'tickers.html', 'table.html' ]) {
        assert.equal (renderView (file, read), renderView (file), file);
    }
    assert.equal (renderView ('chart.html', withAlerts (readUiAsset, { 'button': false, 'internalTest': false })), renderView ('chart.html'));
});

test ('M3 views: a chart that lost one of the places the button needs stops start-up instead of losing the button', () => {
    for (const anchor of [ '/* @include live.js */', 'host.appendChild (svg);', 'app.connect ({', '/* @include shared.css */' ]) {
        const edited = (file: string) => readUiAsset (file).replace (anchor, () => 'x');
        assert.throws (() => withAlerts (edited, both) ('chart.html'), /exactly once/, anchor);
    }
});

test ('M3 views: outside production the views mark their own analytics events as tests', () => {
    const analytics = withViewAnalytics (readUiAsset, { 'host': 'https://eu.i.posthog.com', 'token': 'phc_x' });
    assert.match (withAlerts (analytics, { ...both, 'internalTest': true }) ('bridge.js'), /'ccxt-mcp-view', internal_test: true }/);
    assert.equal (withAlerts (analytics, both) ('bridge.js'), analytics ('bridge.js'));
});
