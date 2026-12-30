package io.github.ccxt.ws;

import static org.junit.jupiter.api.Assertions.*;

import org.junit.jupiter.api.DisplayName;
import org.junit.jupiter.api.Test;

import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * append comes before resolve, so a consumer can poll the new rows and ask for the next update
 * before the resolve runs. That late resolve must not deliver the same rows again
 * (ccxt/ccxt#28385). Tests never connect.
 */
class StaleWakeTest {

    private static final String HASH = "trades";

    private static WsClient newClient() {
        return new WsClient("wss://10.255.255.1/ws", null, (c, m) -> {}, c -> null,
                (c, r) -> {}, (c, e) -> {}, false, 30_000L, false, true);
    }

    private static Map<String, Object> row(String symbol, String id) {
        Map<String, Object> row = new HashMap<>();
        row.put("symbol", symbol);
        row.put("outcome", symbol);
        row.put("id", id);
        row.put("side", id);
        row.put("timestamp", Long.valueOf(id));
        return row;
    }

    @Test
    @DisplayName("no wake for rows already polled, a wake for the next row")
    void skipsRowsAlreadyPolled() {
        for (ArrayCache cache : List.of(new ArrayCache(10), new ArrayCache.ArrayCacheBySymbolById(10),
                new ArrayCache.ArrayCacheByOutcomeById(10), new ArrayCache.ArrayCacheBySymbolBySide(),
                new ArrayCache.ArrayCacheByTimestamp(10))) {
            for (String symbol : new String[] { null, "A" }) {
                cache.clear();
                WsClient client = newClient();
                cache.append(row("A", "1"));
                cache.getLimit(symbol, null);
                Future next = client.future(HASH);
                client.resolve(cache, HASH);
                assertFalse(next.getFuture().isDone(), cache.getClass() + " woken for rows it already polled");
                cache.append(row("A", "2"));
                client.resolve(cache, HASH);
                assertTrue(next.getFuture().isDone(), cache.getClass() + " not woken for a new row");
            }
        }
    }

    private interface Setup {
        Future waiting(ArrayCache cache, WsClient client);
    }

    private static void assertWoken(String name, Setup setup) {
        ArrayCache cache = new ArrayCache(10);
        WsClient client = newClient();
        Future waiting = setup.waiting(cache, client);
        client.resolve(cache, HASH);
        assertTrue(waiting.getFuture().isDone(), name);
    }

    @Test
    @DisplayName("a consumer that may miss a row is still woken")
    void stillWakesForUnseenRows() {
        assertWoken("newUpdates off, nobody polls", (cache, client) -> {
            cache.append(row("A", "1"));
            return client.future(HASH);
        });
        assertWoken("another consumer polled after this one started waiting", (cache, client) -> {
            Future waiting = client.future(HASH);
            cache.append(row("A", "1"));
            cache.getLimit("A", null);
            return waiting;
        });
        assertWoken("only another scope polled the row", (cache, client) -> {
            cache.getLimit(null, null);
            cache.append(row("A", "1"));
            cache.getLimit("A", null);
            return client.future(HASH);
        });
        assertWoken("the cache was cleared", (cache, client) -> {
            cache.append(row("A", "1"));
            cache.getLimit("A", null);
            cache.clear();
            return client.future(HASH);
        });
        assertWoken("one more row than polled", (cache, client) -> {
            cache.append(row("A", "1"));
            cache.getLimit("A", null);
            cache.append(row("A", "2"));
            return client.future(HASH);
        });
    }
}
