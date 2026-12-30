// NO_AUTO_TRANSPILE
import assert from 'assert';
import coinone from '../../coinone.js';

// native ts test, intentionally not transpiled: it freezes the clock of one exchange.
// the v2 api refuses a nonce that is not greater than the previous one for the key.
// Exchange-specific, so it is a standalone `test.<name>.<exchangeid>.ts` file and is not
// wired into tests.init.ts.
// Run: npx tsx ts/src/test/base/test.uniqueNonce.coinone.ts

async function testUniqueNonce () {
    const exchange: any = new coinone ({ 'apiKey': 'key', 'secret': 'secret' });
    // both calls happen in the same millisecond
    const now = 1798674019352;
    exchange.milliseconds = () => now;
    exchange.seconds = () => Math.floor (now / 1000);
    const nonces: number[] = [];
    for (let i = 0; i < 3; i++) {
        const request = exchange.sign ('account/balance', [ 'v2Private' ], 'POST', {});
        nonces.push (Number (JSON.parse (Buffer.from (request['body'], 'base64').toString ())['nonce']));
    }
    assert (nonces[0] >= now, 'the nonce must be in milliseconds, got ' + nonces[0].toString ());
    assert (nonces[1] > nonces[0], 'the second nonce must be greater than the first');
    assert (nonces[2] > nonces[1], 'the third nonce must be greater than the second');
}

export default testUniqueNonce;

const invokedDirectly = process.argv[1] !== undefined && process.argv[1].indexOf ('test.uniqueNonce.coinone') !== -1;
if (invokedDirectly) {
    testUniqueNonce ().then (() => {
        console.log ('test.uniqueNonce.coinone passed');
    }).catch ((e) => {
        console.error (e);
        process.exit (1);
    });
}
