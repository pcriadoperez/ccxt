// ccxt generates the client order id itself, with the broker prefix that tells the exchange
// the order comes from ccxt. It only does so when the caller passed none, so the server must
// not make one up. Runs the real exchange classes with the HTTP call captured.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'fs';
import os from 'os';
import path from 'path';
import { Client, InMemoryTransport } from '@modelcontextprotocol/client';
import { createServer } from '../../ts/factory.js';
import { ccxt } from '../../ts/ccxt-loader.js';
import { MARKET, fakeCcxtModule, fakePoolsDeps, makeConfig } from '../helpers/fake-ccxt.js';

const KEYS = { 'apiKey': 'FAKEKEY123456', 'secret': 'FAKESECRET123456', 'password': 'FAKEPASS123456' };

// the request body createOrder would send to the exchange, placed through create_order
async function sentOrder (exchangeId: string, marketId: string, params: any = {}): Promise<string> {
    const bodies: string[] = [];
    class Captured extends (ccxt as any)[exchangeId] {
        constructor (config: any) {
            super (config);
            const base = (this as any).safeMarketStructure ({ ...MARKET, 'id': marketId, 'baseId': 'BTC', 'quoteId': 'USDT', 'swap': false, 'future': false, 'option': false, 'margin': false, 'info': { 'orderTypes': [ 'LIMIT' ] } });
            (this as any).setMarkets ([ base ]);
        }

        async fetchAccounts (): Promise<any> { // htx looks its account up first
            return [ { 'id': '1', 'type': 'spot', 'info': { 'subtype': '' } } ];
        }

        async fetch (url: string, _method = 'GET', _headers: any = undefined, body: any = undefined): Promise<any> {
            bodies.push (decodeURIComponent (url + ' ' + (body ?? '')));
            throw new (ccxt as any).InsufficientFunds ('captured');
        }
    }
    const { server } = createServer ({
        'config': makeConfig ({ 'acc': { ...KEYS, 'exchange': exchangeId, 'trading': 'live', 'confirm': 'never', 'maxOrderValue': 100 } }),
        'ccxtModule': fakeCcxtModule,
        'poolsDeps': { ...fakePoolsDeps, 'exchangeClass': () => Captured as any, 'isKnownExchange': () => true },
        'version': 'test',
        'journalDir': fs.mkdtempSync (path.join (os.tmpdir (), 'ccxt-mcp-cid-')),
    });
    const [ clientTransport, serverTransport ] = InMemoryTransport.createLinkedPair ();
    const client = new Client ({ 'name': 'cid-test', 'version': '0.0.1' });
    await Promise.all ([ client.connect (clientTransport), server.connect (serverTransport) ]);
    const result: any = await client.callTool ({ 'name': 'create_order', 'arguments': { 'account': 'acc', 'symbol': 'BTC/USDT', 'type': 'limit', 'side': 'buy', 'amount': 0.001, 'price': 40000, params } });
    await client.close ();
    assert.equal (bodies.length, 1, result.content[0].text);
    return bodies[0];
}

for (const [ exchangeId, marketId, expected ] of [
    [ 'binance', 'BTCUSDT', /newClientOrderId=x-/ ],
    [ 'okx', 'BTC-USDT', /"clOrdId":"6b9ad766b55dBCDE/ ],
    [ 'htx', 'btcusdt', /"client-order-id":"AA03022abc/ ],
    [ 'phemex', 'sBTCUSDT', /"clOrdID":"CCXT123456/ ],
    [ 'whitebit', 'BTC_USDT', /"clientOrderId":"ccxt/ ],
    [ 'bit2me', 'BTC/USDT', /"clientOrderId":"CCXT-/ ],
    [ 'alpaca', 'BTC/USDT', /"client_order_id":"ccxt_/ ],
] as [ string, string, RegExp ][]) {
    test ('create_order keeps the client order id ccxt generates: ' + exchangeId, async () => {
        const body = await sentOrder (exchangeId, marketId);
        assert.match (body, expected);
        assert.ok (!body.includes ('ccxtmcp-'));
    });
}

test ('create_order: a client order id the caller passes in params is still used', async () => {
    assert.match (await sentOrder ('binance', 'BTCUSDT', { 'clientOrderId': 'mine-1' }), /newClientOrderId=mine-1/);
});
