import { test } from 'node:test';
import assert from 'node:assert/strict';
import { registerSecret, clearSecrets } from '../../ts/redact.js';
import { AccountExchange } from '../helpers/fake-ccxt.js';
import { ACCOUNT_CALLS, ACCOUNT_UI_TOOLS, DATASET_KEYS, callRaw, connect, connectAccount, hasDataset, uiUri, withUiMode } from '../helpers/ui-client.js';

// The account views over a real client <-> server pair (see test/helpers/ui-client.ts). This
// file: where the view payload goes (CCXT_MCP_UI, hosts without MCP Apps, both protocol
// eras), when the views exist at all, errors, and redaction.

test ('account views: a host without the MCP Apps extension gets the summary only — no dataset', async () => {
    const client = await connectAccount ({ 'ui': false });
    for (const [ name, args, fallback ] of ACCOUNT_CALLS) {
        const { envelope, structured } = await callRaw (client, name, args);
        assert.equal (envelope.ok, true, name);
        assert.equal (envelope.meta.ui, 'unsupported', name);
        assert.match (envelope.meta.notice, /did not advertise MCP Apps/, name);
        assert.ok (envelope.meta.notice.includes (fallback), name + ' names its fallback tool');
        // structuredContent always holds the summary (the outputSchema requires it), never the rows
        assert.equal (structured.ui, 'unsupported', name);
        assert.deepEqual (structured.summary, envelope.data, name);
        assert.equal (hasDataset (name, structured), false, name);
        for (const key of DATASET_KEYS[name]) {
            assert.ok (!(key in structured), name + ' must not carry ' + key);
        }
    }
    await client.close ();
});

test ('account views: the 2026-07-28 era reads the capabilities per request, like the market views', async () => {
    const client = await connectAccount ({ 'era': 'modern' });
    for (const [ name, args ] of ACCOUNT_CALLS) {
        const { envelope, structured } = await callRaw (client, name, args);
        assert.equal (envelope.meta.ui, 'displayed', name);
        assert.equal (hasDataset (name, structured), true, name);
    }
    await client.close ();
});

test ('account views: CCXT_MCP_UI=always attaches the dataset for any host, =off never does and drops the ui:// link', async () => {
    await withUiMode ('always', async () => {
        const client = await connectAccount ({ 'ui': false });
        for (const [ name, args, fallback ] of ACCOUNT_CALLS) {
            const { envelope, structured } = await callRaw (client, name, args);
            assert.equal (envelope.meta.ui, 'displayed', name);
            assert.ok (!envelope.meta.notice.includes (fallback), name);
            assert.equal (structured.view, ACCOUNT_UI_TOOLS[name], name);
            assert.equal (hasDataset (name, structured), true, name);
        }
        await client.close ();
    });
    await withUiMode ('off', async () => {
        const client = await connectAccount ();
        for (const [ name, args, fallback ] of ACCOUNT_CALLS) {
            const { envelope, structured } = await callRaw (client, name, args);
            assert.equal (envelope.ok, true, name);
            assert.equal (envelope.meta.ui, 'off', name);
            assert.ok (envelope.meta.notice.includes (fallback), name);
            assert.equal (hasDataset (name, structured), false, name);
        }
        const { tools } = await client.listTools ();
        for (const [ name ] of ACCOUNT_CALLS) {
            const tool: any = tools.find ((entry: any) => entry.name === name);
            assert.ok (tool !== undefined, name + ' must stay listed');
            assert.ok (tool._meta === undefined || !('ui' in tool._meta), name + ' must not advertise a view');
        }
        await client.close ();
    });
});

test ('account views: an unknown account is UNKNOWN_ACCOUNT, plain text, no view payload — nothing is fetched', async () => {
    const client = await connectAccount ();
    for (const [ name ] of ACCOUNT_CALLS) {
        const { result, envelope } = await callRaw (client, name, { 'account': 'nope' });
        assert.equal (result.isError, true, name);
        assert.equal (envelope.ok, false, name);
        assert.equal (envelope.error.code, 'UNKNOWN_ACCOUNT', name);
        assert.match (envelope.error.message, /main, paper, demo/, name);
        assert.ok (!('structuredContent' in result), name);
    }
    assert.deepEqual (AccountExchange.calls, []);
    await client.close ();
});

test ('account views: credentials are never arguments — a key in params is refused before any call', async () => {
    const client = await connectAccount ();
    for (const [ name, args ] of ACCOUNT_CALLS) {
        const { result, envelope } = await callRaw (client, name, { ...args, 'params': { 'apiKey': 'X' } });
        assert.equal (envelope.ok, false, name);
        assert.equal (envelope.error.code, 'BAD_REQUEST', name);
        assert.match (envelope.error.message, /refused "params\.apiKey"/, name);
        assert.ok (!('structuredContent' in result), name);
    }
    assert.deepEqual (AccountExchange.calls, []);
    const { tools } = await client.listTools ();
    for (const [ name ] of ACCOUNT_CALLS) {
        const properties = Object.keys ((tools.find ((tool: any) => tool.name === name) as any).inputSchema.properties);
        for (const credential of [ 'apiKey', 'secret', 'password', 'privateKey' ]) {
            assert.ok (!properties.includes (credential), name + ' must not take ' + credential);
        }
    }
    await client.close ();
});

test ('account views: an exchange failure takes the normal error path (text only)', async () => {
    class Failing extends AccountExchange {
        async fetchBalance (): Promise<any> {
            throw new Error ('fakex down for maintenance');
        }

        async fetchOpenOrders (): Promise<any> {
            throw new Error ('fakex down for maintenance');
        }

        async fetchPositions (): Promise<any> {
            throw new Error ('fakex down for maintenance');
        }
    }
    const client = await connectAccount ({ 'exchangeClass': Failing });
    for (const [ name, args ] of ACCOUNT_CALLS) {
        const { result, envelope } = await callRaw (client, name, args);
        assert.equal (result.isError, true, name);
        assert.equal (envelope.ok, false, name);
        assert.match (envelope.error.message, /down for maintenance/, name);
        assert.ok (!('structuredContent' in result), name);
    }
    await client.close ();
});

test ('account views: their tools and ui:// resources exist only where the profile and tiers register them', async () => {
    const accountUris = Object.keys (ACCOUNT_UI_TOOLS).map (uiUri);
    const listed = async (client: any) => ({
        'names': (await client.listTools ()).tools.map ((tool: any) => tool.name),
        'uris': (await client.listResources ()).resources.map ((resource: any) => resource.uri),
    });
    // every tier listed (the default): the views and their resources are there
    let client = await connect ();
    let found = await listed (client);
    for (const [ name ] of ACCOUNT_CALLS) {
        assert.ok (found.names.includes (name), name);
    }
    assert.ok (accountUris.every ((uri) => found.uris.includes (uri)));
    await client.close ();
    // hideDisabledTools without an account: no account tool, and so no account view
    client = await connect ({ 'settings': { 'hideDisabledTools': true } });
    found = await listed (client);
    assert.ok (!found.names.some ((name: string) => name in ACCOUNT_UI_TOOLS));
    assert.ok (!found.uris.some ((uri: string) => accountUris.includes (uri)), 'no resource for a view whose tool is not registered');
    assert.ok (found.names.includes ('show_chart') && found.uris.includes (uiUri ('show_chart')));
    await client.close ();
    // the core profile does not list them (its size budget); an explicit list can
    client = await connect ({ 'settings': { 'tools': 'core' } });
    found = await listed (client);
    assert.ok (!found.uris.some ((uri: string) => accountUris.includes (uri)));
    await client.close ();
    client = await connect ({ 'settings': { 'tools': 'core,show_balance' } });
    found = await listed (client);
    assert.ok (found.names.includes ('show_balance') && !found.names.includes ('show_orders'));
    assert.ok (found.uris.includes (uiUri ('show_balance')) && !found.uris.includes (uiUri ('show_orders')));
    await client.close ();
});

test ('secrets: a credential echoed by account data is redacted in text AND in the view payload', async () => {
    const SECRET = 'LEAKEDKEY99887766';
    class Leaky extends AccountExchange {
        async fetchOpenOrders (symbol?: string, since?: number, limit?: number, params: any = {}): Promise<any> {
            const orders = await super.fetchOpenOrders (symbol, since, limit, params);
            orders[0].clientOrderId = 'cid-' + SECRET;
            orders[0].id = SECRET;
            return orders;
        }
    }
    registerSecret (SECRET);
    try {
        const client = await connectAccount ({ 'exchangeClass': Leaky });
        const orders = await callRaw (client, 'show_orders', { 'account': 'main' });
        assert.equal (orders.structured.orders.length, 5);
        assert.ok (!JSON.stringify (orders.result).includes (SECRET), 'show_orders leaked a registered secret');
        // and the configured credentials themselves never appear in any account view result
        for (const [ name, args ] of ACCOUNT_CALLS) {
            const { result } = await callRaw (client, name, args);
            for (const value of [ 'FAKEKEY123456', 'FAKESECRET123456' ]) {
                assert.ok (!JSON.stringify (result).includes (value), name + ' leaked ' + value);
            }
        }
        await client.close ();
    } finally {
        clearSecrets ();
    }
});
