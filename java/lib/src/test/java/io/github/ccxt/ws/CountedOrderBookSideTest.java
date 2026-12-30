package io.github.ccxt.ws;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

import org.junit.jupiter.api.Test;

class CountedOrderBookSideTest {

    private static List<Object> row(Object... cells) {
        return new ArrayList<>(Arrays.asList(cells));
    }

    private static WsOrderBook.CountedOrderBook book(Object depth) {
        // same input and result as the counted book in ts/src/pro/test/base/test.orderBook.ts
        Map<String, Object> snapshot = new HashMap<>();
        snapshot.put("symbol", "BTC/USDT");
        snapshot.put("timestamp", 1574827239000L);
        snapshot.put("nonce", 69L);
        snapshot.put("bids", List.of(row(10.0, 10.0, 1L), row(9.1, 11.0, 1L), row(8.2, 12.0, 1L), row(7.3, 13.0, 1L),
            row(7.3, 0.0, 1L), row(6.4, 14.0, 5L), row(4.5, 13.0, 5L), row(4.5, 13.0, 1L), row(4.5, 13.0, 0L)));
        snapshot.put("asks", List.of(row(13.3, 13.0, 3L), row(12.2, 14.0, 3L), row(11.1, 13.0, 3L), row(11.1, 13.0, 12L)));
        return new WsOrderBook.CountedOrderBook(snapshot, depth);
    }

    @Test void aZeroCountOrSizeRemovesTheLevel() {
        WsOrderBook book = book(null);
        assertEquals(List.of(row(10.0, 10.0, 1L), row(9.1, 11.0, 1L), row(8.2, 12.0, 1L), row(6.4, 14.0, 5L)), book.bids.snapshot());
        assertEquals(List.of(row(11.1, 13.0, 12L), row(12.2, 14.0, 3L), row(13.3, 13.0, 3L)), book.asks.snapshot());
        assertEquals("BTC/USDT", book.symbol);
        assertEquals("2019-11-27T04:00:39.000Z", book.datetime);
        assertEquals(69L, book.nonce);

        // bitfinex removes a level with a count of 0 and a size of 1
        book.bids.storeArray(row(10.0, 1.0, 0.0));
        assertEquals(row(9.1, 11.0, 1L), book.bids.get(0));
        book.asks.storeArray(row(11.1, 1.0, null));
        assertEquals(row(12.2, 14.0, 3L), book.asks.get(0));
        // a removal of a level that is not there adds nothing
        book.asks.storeArray(row(12.0, 1.0, 0L));
        assertEquals(2, book.asks.size());
    }

    @Test void aThirdCellThatIsNotANumberIsKept() {
        WsOrderBook book = book(null);
        List<Object> raw = row("9.5", "2.0");
        book.bids.storeArray(row(9.5, 2.0, raw));
        assertEquals(row(9.5, 2.0, raw), book.bids.get(1));
        book.bids.storeArray(row(9.5, 0.0, row("9.5", "0")));
        assertEquals(row(9.1, 11.0, 1L), book.bids.get(1));
    }

    @Test void limitResetAndCopyKeepCountingLevels() {
        WsOrderBook book = book(2);
        book.limit();
        assertEquals(2, book.bids.size());
        assertEquals(2, book.asks.size());
        WsOrderBook copy = book.copy();
        copy.bids.storeArray(row(10.0, 1.0, 0L));
        assertEquals(1, copy.bids.size());
        assertEquals(2, book.bids.size());
        book.reset(new HashMap<>());
        book.bids.storeArray(row(5.0, 1.0, 2L));
        book.bids.storeArray(row(5.0, 1.0, 0L));
        assertEquals(0, book.bids.size());
    }

    @Test void storeWithoutACountIsRejected() {
        assertThrows(UnsupportedOperationException.class, () -> book(null).bids.store(10.0, 1.0));
    }
}
