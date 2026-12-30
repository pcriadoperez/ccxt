package io.github.ccxt.ws;

import static org.junit.jupiter.api.Assertions.*;

import io.github.ccxt.errors.RequestTimeout;

import org.junit.jupiter.api.Test;

import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.TimeUnit;

/**
 * A server (or a proxy in front of it) that accepts the TCP connection and never
 * answers the upgrade request must fail the pending watch calls, not hang them.
 */
class WsClientConnectionTimeoutTest {

    @Test
    void unansweredHandshakeRejectsPendingFuturesAndClosesTheSocket() throws Exception {
        try (ServerSocket server = new ServerSocket(0, 1, InetAddress.getLoopbackAddress())) {
            WsClient client = new WsClient(
                    "ws://127.0.0.1:" + server.getLocalPort(),
                    null,
                    /* handleMessage */ (c, m) -> {},
                    /* ping */ c -> null,
                    /* onClose */ (c, r) -> {},
                    /* onError */ (c, e) -> {},
                    /* verbose */ false,
                    /* keepAlive */ 30_000L,
                    /* decompressBinary */ false,
                    /* validateServerSsl */ true);
            client.connectionTimeout = 300;
            try {
                Future ticker = client.future("ticker");
                client.connect(0);
                try (Socket accepted = server.accept()) {
                    ExecutionException failure = assertThrows(ExecutionException.class,
                            () -> ticker.getFuture().get(5, TimeUnit.SECONDS));
                    assertInstanceOf(RequestTimeout.class, failure.getCause());
                    accepted.setSoTimeout(5000);
                    accepted.getInputStream().readAllBytes(); // returns once the client has closed its side
                }
            } finally {
                client.close();
            }
        }
    }
}
