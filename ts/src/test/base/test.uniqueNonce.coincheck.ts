// NO_AUTO_TRANSPILE
import assert from 'assert';
import coincheck from '../../coincheck.js';

// native ts test, intentionally not transpiled: it freezes the clock of one exchange.
// coincheck refuses a nonce that is not greater than the previous one for the key.
// Exchange-specific, so it is a standalone `test.<name>.<exchangeid>.ts` file and is not
// wired into tests.init.ts.
// Run: npx tsx ts/src/test/base/test.uniqueNonce.coincheck.ts

async function testUniqueNonce () {
    const exchange: any = new coincheck ({ 'apiKey': 'key', 'secret': 'secret' });
    // both calls happen in the same millisecond
    const now = 1798674019352;
    exchange.milliseconds = () => now;
    exchange.seconds = () => Math.floor (now / 1000);
    const nonces: number[] = [];
    for (let i = 0; i < 3; i++) {
        const request = exchange.sign ('exchange/orders', [ 'private' ], 'POST', {});
        nonces.push (Number (request['headers']['ACCESS-NONCE']));
    }
    assert (nonces[0] >= now, 'the nonce must be in milliseconds, got ' + nonces[0].toString ());
    assert (nonces[1] > nonces[0], 'the second nonce must be greater than the first');
    assert (nonces[2] > nonces[1], 'the third nonce must be greater than the second');
}

export default testUniqueNonce;

const invokedDirectly = process.argv[1] !== undefined && process.argv[1].indexOf ('test.uniqueNonce.coincheck') !== -1;
if (invokedDirectly) {
    testUniqueNonce ().then (() => {
        console.log ('test.uniqueNonce.coincheck passed');
    }).catch ((e) => {
        console.error (e);
        process.exit (1);
    });
}
