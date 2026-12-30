package io.github.ccxt;

import static org.junit.jupiter.api.Assertions.*;

import io.github.ccxt.errors.RequestTimeout;
import io.github.ccxt.exchanges.Binance;

import org.junit.jupiter.api.Test;

import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.TimeUnit;

/** `timeout` covers the whole response, not only the wait for its headers. */
class FetchTimeoutTest {

    @Test
    void stalledBodyTimesOutAndClosesTheConnection() throws Exception {
        try (ServerSocket server = new ServerSocket(0, 1, InetAddress.getLoopbackAddress())) {
            Binance exchange = new Binance();
            exchange.timeout = 500L;
            CompletableFuture<Object> response = exchange.fetch("http://127.0.0.1:" + server.getLocalPort() + "/", "GET", null, null);
            try (Socket socket = server.accept()) {
                BufferedReader request = new BufferedReader(new InputStreamReader(socket.getInputStream(), StandardCharsets.UTF_8));
                while (!request.readLine().isEmpty()) {
                    // skip the request
                }
                socket.getOutputStream().write("HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n{".getBytes(StandardCharsets.UTF_8));
                socket.getOutputStream().flush();
                ExecutionException failure = assertThrows(ExecutionException.class, () -> response.get(5, TimeUnit.SECONDS));
                assertInstanceOf(RequestTimeout.class, failure.getCause());
                socket.setSoTimeout(5000);
                assertNull(request.readLine(), "the client must close the connection");
            }
        }
    }
}
