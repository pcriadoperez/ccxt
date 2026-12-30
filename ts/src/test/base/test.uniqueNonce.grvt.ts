// NO_AUTO_TRANSPILE
import assert from 'assert';
import grvt from '../../grvt.js';

// native ts test, intentionally not transpiled: it freezes the clock of one exchange.
// grvt ignores a request that has the same signature as an earlier one, so two identical
// orders need different nonces.
// Exchange-specific, so it is a standalone `test.<name>.<exchangeid>.ts` file and is not
// wired into tests.init.ts.
// Run: npx tsx ts/src/test/base/test.uniqueNonce.grvt.ts

async function testUniqueNonce () {
    const exchange: any = new grvt ({});
    // every call happens in the same millisecond
    const now = 1798674019352;
    exchange.milliseconds = () => now;
    exchange.seconds = () => Math.floor (now / 1000);
    const first = exchange.defaultSignature ();
    const second = exchange.defaultSignature ();
    assert.strictEqual (first['expiration'], second['expiration']);
    assert.notStrictEqual (first['nonce'], second['nonce'], 'two requests must not share a nonce');
    assert (second['nonce'] <= 4294967295, 'the nonce must fit into uint32');
}

export default testUniqueNonce;

const invokedDirectly = process.argv[1] !== undefined && process.argv[1].indexOf ('test.uniqueNonce.grvt') !== -1;
if (invokedDirectly) {
    testUniqueNonce ().then (() => {
        console.log ('test.uniqueNonce.grvt passed');
    }).catch ((e) => {
        console.error (e);
        process.exit (1);
    });
}
