// A write whose outcome is unknown (timeout after dispatch, unreadable response, crash) may
// have gone through. An agent that simply calls again must be stopped by the server, not by
// the wording of a hint: these tests pin that no second write is dispatched until the caller
// names the earlier intent as reconciled.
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
class InsufficientFunds extends Error {}

const SANDBOX = { 'apiKey': 'FAKEKEY123456', 'secret': 'FAKESECRET123456', 'sandbox': true, 'trading': true, 'funds': true, 'implicitWrites': true, 'maxOrderValue': 1000 } as const;
const ORDER = { 'account': 'acc', 'symbol': 'BTC/USDT', 'type': 'limit', 'side': 'buy', 'amount': 0.001, 'price': 40000 };

interface Venue { accepted: string[], failWith: Error | undefined }

// the venue ACCEPTS the write, then the response is lost: the worst case for a blind retry
function setup (account: any = {}, journalDir = fs.mkdtempSync (path.join (os.tmpdir (), 'ccxt-mcp-retry-'))) {
    const venue: Venue = { 'accepted': [], 'failWith': new RequestTimeout ('fakex POST https://fakex.test/order request timed out') };
    const accept = (what: string): any => {
        if (venue.failWith instanceof InsufficientFunds) {
            throw venue.failWith;
        }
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

test ('create_order: a retry after an unknown outcome is refused and places nothing', async () => {
    const { venue, connect } = setup ();
    const client = await connect ();
    const first = await call (client, 'create_order', ORDER);
    assert.equal (first.error.code, 'UNKNOWN_OUTCOME');
    assert.ok (first.error.intentId, 'the caller can name the intent it reconciled');
    venue.failWith = undefined; // the exchange is healthy again: only the server can stop this
    const retry = await call (client, 'create_order', ORDER);
    assert.deepEqual (venue.accepted, [ 'buy' ], 'the retry must not reach the exchange');
    assert.equal (retry.error.code, 'UNRESOLVED_WRITE');
    assert.equal (retry.error.retryable, false);
    assert.ok (retry.error.message.includes (first.error.intentId));
    await client.close ();
});

test ('create_order: a retry with a tweaked size, price or type is still the same order', async () => {
    const { venue, connect } = setup ();
    const client = await connect ();
    await call (client, 'create_order', ORDER);
    venue.failWith = undefined;
    for (const tweak of [ { 'price': 40100 }, { 'amount': 0.002 }, { 'type': 'market', 'price': undefined }, { 'params': { 'clientOrderId': 'mine' } } ]) {
        const retry = await call (client, 'create_order', { ...ORDER, ...tweak });
        assert.equal (retry.error?.code, 'UNRESOLVED_WRITE', JSON.stringify (tweak));
    }
    assert.equal (venue.accepted.length, 1);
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

test ('create_order: the other side and other accounts are not held up', async () => {
    const { venue, connect } = setup ();
    const client = await connect ();
    await call (client, 'create_order', ORDER);
    venue.failWith = undefined;
    assert.equal ((await call (client, 'create_order', { ...ORDER, 'side': 'sell' })).ok, true);
    assert.equal ((await call (client, 'create_order', { ...ORDER, 'account': 'other' })).ok, true);
    await client.close ();
});

test ('create_order: parallel identical calls dispatch once when the first outcome is unknown', async () => {
    const { venue, connect } = setup ();
    const client = await connect ();
    const results = await Promise.all ([ 1, 2, 3 ].map (() => call (client, 'create_order', ORDER)));
    assert.equal (venue.accepted.length, 1);
    assert.deepEqual (results.map ((r) => r.error.code).sort (), [ 'UNKNOWN_OUTCOME', 'UNRESOLVED_WRITE', 'UNRESOLVED_WRITE' ]);
    await client.close ();
});

test ('the hold survives a server restart, and get_safety_status lists it', async () => {
    const first = setup ();
    const before = await first.connect ();
    const unknown = await call (before, 'create_order', ORDER);
    await before.close ();
    const second = setup ({}, first.journalDir);
    second.venue.failWith = undefined;
    const after = await second.connect ();
    const status = await call (after, 'get_safety_status', {});
    assert.deepEqual (status.data.unresolvedIntents.map ((i: any) => i.intentId), [ unknown.error.intentId ]);
    assert.equal ((await call (after, 'create_order', ORDER)).error?.code, 'UNRESOLVED_WRITE');
    assert.equal (second.venue.accepted.length, 0);
    await after.close ();
});

test ('a definitive rejection does not hold up the next order', async () => {
    const { venue, connect } = setup ();
    const client = await connect ();
    venue.failWith = new InsufficientFunds ('fakex insufficient balance');
    assert.equal ((await call (client, 'create_order', ORDER)).error.code, 'INSUFFICIENT_FUNDS');
    venue.failWith = undefined;
    assert.equal ((await call (client, 'create_order', ORDER)).ok, true);
    await client.close ();
});

test ('reconciledIds releases the hold, but only through a confirmation', async () => {
    const { venue, connect } = setup (); // sandbox: orders normally run without a preview
    const client = await connect ();
    const { intentId } = (await call (client, 'create_order', ORDER)).error;
    venue.failWith = undefined;
    const wrong = await call (client, 'create_order', { ...ORDER, 'reconciledIds': [ 'not-the-intent' ] });
    assert.equal (wrong.error.code, 'UNRESOLVED_WRITE');
    const released = { ...ORDER, 'reconciledIds': [ intentId ] };
    const preview = await call (client, 'create_order', released);
    assert.ok (preview.meta?.confirmToken, 'a confirmation is required even on a sandbox account');
    assert.match (JSON.stringify (preview), /may already have been executed/);
    assert.equal ((await call (client, 'create_order', ORDER)).error.code, 'UNRESOLVED_WRITE', 'a preview alone releases nothing');
    const placed = await call (client, 'create_order', { ...released, 'confirm': preview.meta.confirmToken });
    assert.equal (placed.ok, true);
    assert.equal (venue.accepted.length, 2);
    assert.equal ((await call (client, 'create_order', ORDER)).ok, true, 'once reconciled, later orders are normal again');
    assert.deepEqual ((await call (client, 'get_safety_status', {})).data.unresolvedIntents, []);
    await client.close ();
});

test ('confirm "never" accounts are held too, and released by the intent id alone', async () => {
    const { venue, connect } = setup ({ 'confirm': 'never' });
    const client = await connect ();
    const { intentId } = (await call (client, 'create_order', ORDER)).error;
    venue.failWith = undefined;
    assert.equal ((await call (client, 'create_order', ORDER)).error?.code, 'UNRESOLVED_WRITE');
    assert.equal ((await call (client, 'create_order', { ...ORDER, 'reconciledIds': [ intentId ] })).ok, true);
    await client.close ();
});

for (const [ tool, args ] of [
    [ 'withdraw', { 'account': 'acc', 'code': 'USDT', 'amount': 10, 'address': 'FAKEADDRESS123' } ],
    [ 'transfer', { 'account': 'acc', 'code': 'USDT', 'amount': 10, 'fromAccount': 'spot', 'toAccount': 'swap' } ],
    [ 'call_implicit_write', { 'account': 'acc', 'method': 'privatePostOrderCancel', 'params': { 'id': '1' } } ],
] as [ string, any ][]) {
    test (tool + ': a retry after an unknown outcome is refused before any preview', async () => {
        const { venue, connect } = setup ();
        const client = await connect ();
        const preview = await call (client, tool, args);
        const first = await call (client, tool, { ...args, 'confirm': preview.meta.confirmToken });
        assert.equal (first.error.code, 'UNKNOWN_OUTCOME');
        venue.failWith = undefined;
        const retry = await call (client, tool, args);
        assert.equal (retry.error?.code, 'UNRESOLVED_WRITE');
        assert.equal (venue.accepted.length, 1);
        const released = { ...args, 'reconciledIds': [ first.error.intentId ] };
        const again = await call (client, tool, released);
        assert.equal ((await call (client, tool, { ...released, 'confirm': again.meta.confirmToken })).ok, true);
        await client.close ();
    });
}
