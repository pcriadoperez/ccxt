package io.github.ccxt;

import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertInstanceOf;
import static org.junit.jupiter.api.Assertions.assertThrows;

import io.github.ccxt.errors.NetworkError;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.TimeUnit;
import org.junit.jupiter.api.Test;

/** The connection can close between connect() and the subscribe message. The caller must get an error then. */
class WatchSendFailureTest {

    private static final String URL = "wss://example.invalid/ws";

    private static Client closedClient(Exchange exchange) {
        Client client = exchange.client(URL);
        client.startedConnecting = true;
        client.connected.complete(true); // connected once, but there is no open channel
        return client;
    }

    private static void assertRejected(CompletableFuture<Object> watched) {
        ExecutionException error = assertThrows(ExecutionException.class, () -> watched.get(5, TimeUnit.SECONDS));
        Throwable cause = error.getCause();
        while (cause instanceof java.util.concurrent.CompletionException) {
            cause = cause.getCause();
        }
        assertInstanceOf(NetworkError.class, cause);
    }

    @Test void watchRejectsWhenTheMessageCannotBeSent() {
        Exchange exchange = new Exchange(new HashMap<>());
        Client client = closedClient(exchange);
        assertRejected(exchange.watch(URL, "ticker", Map.of("op", "subscribe"), "ticker", null));
        assertFalse(client.subscriptionsMap().containsKey("ticker"));
    }

    @Test void watchMultipleRejectsWhenTheMessageCannotBeSent() {
        Exchange exchange = new Exchange(new HashMap<>());
        Client client = closedClient(exchange);
        List<String> hashes = List.of("ticker:a", "ticker:b");
        assertRejected(exchange.watchMultiple(URL, hashes, Map.of("op", "subscribe"), hashes, null));
        assertFalse(client.subscriptionsMap().containsKey("ticker:a"));
        assertFalse(client.subscriptionsMap().containsKey("ticker:b"));
    }
}
