// NO_AUTO_TRANSPILE
import assert from 'assert';
import fs from 'fs';
import extended from '../../extended.js';

// native ts test, intentionally not transpiled: it freezes the clock of one exchange.
// extended refuses an order that has the same hash as an earlier one, so two identical
// orders need different nonces.
// Exchange-specific, so it is a standalone `test.<name>.<exchangeid>.ts` file and is not
// wired into tests.init.ts.
// Run: npx tsx ts/src/test/base/test.uniqueNonce.extended.ts

async function testUniqueNonce () {
    const exchange: any = new extended ({ 'privateKey': '0x12345', 'options': { 'account': { 'accountId': '234567', 'l2Key': '0x2c8d6a606f3b2752584aadc186f7034db784dd59ed60ff1dc50695257fc61cf', 'l2Vault': '123456' }}});
    exchange.setMarkets (JSON.parse (fs.readFileSync ('ts/src/test/static/markets/extended.json', 'utf8')));
    // every call happens in the same millisecond
    const now = 1798674019352;
    exchange.milliseconds = () => now;
    exchange.seconds = () => Math.floor (now / 1000);
    const first = await exchange.createExtendedOrderRequest ('BTC/USDC:USDC', 'limit', 'buy', 0.1, 50);
    const second = await exchange.createExtendedOrderRequest ('BTC/USDC:USDC', 'limit', 'buy', 0.1, 50);
    assert.notStrictEqual (first['request']['nonce'], second['request']['nonce'], 'two orders must not share a nonce');
    assert.notDeepStrictEqual (first['request']['settlement']['signature'], second['request']['settlement']['signature'], 'two orders must not share a signature');
    assert (Number (second['request']['nonce']) <= 2147483648, 'the nonce must be at most 2^31');
}

export default testUniqueNonce;

const invokedDirectly = process.argv[1] !== undefined && process.argv[1].indexOf ('test.uniqueNonce.extended') !== -1;
if (invokedDirectly) {
    testUniqueNonce ().then (() => {
        console.log ('test.uniqueNonce.extended passed');
    }).catch ((e) => {
        console.error (e);
        process.exit (1);
    });
}
