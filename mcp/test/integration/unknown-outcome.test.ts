// A write whose answer is lost may have gone through. The server says so and how to check, and
// never stops the caller from placing the next order, identical or not.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'fs';
import os from 'os';
import path from 'path';
import { Client, InMemoryTransport } from '@modelcontextprotocol/client';
import { createServer } from '../../ts/factory.js';
import { FakeExchange, fakeCcxtModule, fakePoolsDeps, makeConfig } from '../helpers/fake-ccxt.js';

// matched by class name, as the real ccxt classes are
class RequestTimeout extends Error {}

const SANDBOX = { 'apiKey': 'FAKEKEY123456', 'secret': 'FAKESECRET123456', 'sandbox': true, 'trading': true, 'funds': true, 'implicitWrites': true, 'maxOrderValue': 1000 } as const;
const ORDER = { 'account': 'acc', 'symbol': 'BTC/USDT', 'type': 'limit', 'side': 'buy', 'amount': 0.001, 'price': 40000 };

interface Venue { accepted: string[], failWith: Error | undefined }

// the venue ACCEPTS the write, then the response is lost: the worst case for a blind retry
function setup (account: any = {}, journalDir = fs.mkdtempSync (path.join (os.tmpdir (), 'ccxt-mcp-retry-'))) {
    const venue: Venue = { 'accepted': [], 'failWith': new RequestTimeout ('fakex POST https://fakex.test/order request timed out') };
    const accept = (what: string): any => {
        venue.accepted.push (what);
        if (venue.failWith !== undefined) {
            throw venue.failWith;
        }
        return { 'id': what + '-' + venue.accepted.length, 'status': 'open' };
    };
    class LossyExchange extends FakeExchange {
        constructor (config: Record<string, any> = {}) {
            super (config);
            (this as any)['privatePostOrderCancel'] = async () => accept ('raw');
        }

        async createOrder (_symbol: string, _type: string, side: string): Promise<any> {
            return accept (side);
        }

        async withdraw (): Promise<any> {
            return accept ('withdraw');
        }

        async transfer (): Promise<any> {
            return accept ('transfer');
        }
    }
    const connect = async (): Promise<Client> => {
        const { server } = createServer ({
            'config': makeConfig ({ 'acc': { ...SANDBOX, ...account }, 'other': { ...SANDBOX, ...account } }),
            'ccxtModule': fakeCcxtModule,
            'poolsDeps': { ...fakePoolsDeps, 'exchangeClass': () => LossyExchange },
            'version': 'test',
            journalDir,
        });
        const [ clientTransport, serverTransport ] = InMemoryTransport.createLinkedPair ();
        const client = new Client ({ 'name': 'retry-test', 'version': '0.0.1' });
        await Promise.all ([ client.connect (clientTransport), server.connect (serverTransport) ]);
        return client;
    };
    return { venue, connect, journalDir };
}

async function call (client: Client, name: string, args: any): Promise<any> {
    const result: any = await client.callTool ({ name, 'arguments': args });
    return JSON.parse (result.content[0].text);
}

test ('create_order: a lost answer says the order may exist and how to check', async () => {
    const { venue, connect } = setup ();
    const client = await connect ();
    const { error } = await call (client, 'create_order', ORDER);
    assert.equal (venue.accepted.length, 1, 'the exchange did take it');
    assert.equal (error.code, 'UNKNOWN_OUTCOME');
    assert.equal (error.retryable, false);
    assert.match (error.hint, /may or may not have gone through.*get_orders/);
    await client.close ();
});

test ('create_order: the next identical order is not held up after a lost answer', async () => {
    const { venue, connect } = setup ();
    const client = await connect ();
    await call (client, 'create_order', ORDER);
    venue.failWith = undefined;
    assert.equal ((await call (client, 'create_order', ORDER)).ok, true);
    assert.equal (venue.accepted.length, 2);
    await client.close ();
});

test ('create_order: identical orders one after another, or at once, all go through when each gets an answer', async () => {
    const { venue, connect } = setup ();
    venue.failWith = undefined;
    const client = await connect ();
    for (let i = 0; i < 3; i++) {
        assert.equal ((await call (client, 'create_order', ORDER)).ok, true);
    }
    const parallel = await Promise.all ([ 1, 2 ].map (() => call (client, 'create_order', ORDER)));
    assert.ok (parallel.every ((r) => r.ok));
    assert.equal (venue.accepted.length, 5, 'repeating an order is allowed');
    await client.close ();
});

for (const [ tool, args, where ] of [
    [ 'withdraw', { 'account': 'acc', 'code': 'USDT', 'amount': 10, 'address': 'FAKEADDRESS123' }, /fetchWithdrawals/ ],
    [ 'transfer', { 'account': 'acc', 'code': 'USDT', 'amount': 10, 'fromAccount': 'spot', 'toAccount': 'swap' }, /fetchTransfers/ ],
    [ 'call_implicit_write', { 'account': 'acc', 'method': 'privatePostOrderCancel', 'params': { 'id': '1' } }, /read endpoint/ ],
] as [ string, any, RegExp ][]) {
    test (tool + ': a lost answer points at where to check', async () => {
        const { connect } = setup ();
        const client = await connect ();
        const preview = await call (client, tool, args);
        const { error } = await call (client, tool, { ...args, 'confirm': preview.meta.confirmToken });
        assert.equal (error.code, 'UNKNOWN_OUTCOME');
        assert.match (error.hint, where);
        await client.close ();
    });
}
