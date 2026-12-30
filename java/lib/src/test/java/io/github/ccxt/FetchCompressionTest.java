package io.github.ccxt;

import static org.junit.jupiter.api.Assertions.*;

import com.sun.net.httpserver.HttpServer;

import io.github.ccxt.exchanges.Binance;

import org.junit.jupiter.api.AfterEach;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;

import java.io.ByteArrayOutputStream;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.Map;
import java.util.concurrent.TimeUnit;
import java.util.zip.GZIPOutputStream;

/** REST requests ask for gzip and inflate the reply, as the other languages do. */
class FetchCompressionTest {

    private HttpServer server;
    private volatile List<String> acceptEncoding;
    private volatile byte[] reply;

    @BeforeEach
    void start() throws Exception {
        ByteArrayOutputStream compressed = new ByteArrayOutputStream();
        try (GZIPOutputStream gzip = new GZIPOutputStream(compressed)) {
            gzip.write("{\"a\":1}".getBytes(StandardCharsets.UTF_8));
        }
        reply = compressed.toByteArray();
        server = HttpServer.create(new InetSocketAddress(InetAddress.getLoopbackAddress(), 0), 0);
        server.createContext("/", call -> {
            acceptEncoding = call.getRequestHeaders().get("Accept-Encoding");
            call.getResponseHeaders().add("Content-Encoding", "gzip");
            call.sendResponseHeaders(200, reply.length == 0 ? -1 : reply.length);
            call.getResponseBody().write(reply);
            call.close();
        });
        server.start();
    }

    @AfterEach
    void stop() {
        server.stop(0);
    }

    private Object fetch(Map<String, Object> headers) throws Exception {
        return new Binance().fetch("http://127.0.0.1:" + server.getAddress().getPort() + "/", "GET", headers, null).get(10, TimeUnit.SECONDS);
    }

    @Test
    void asksForGzipAndInflatesTheReply() throws Exception {
        Object response = fetch(null);
        assertEquals(List.of("gzip"), acceptEncoding);
        assertEquals("1", String.valueOf(((Map<?, ?>) response).get("a")));
    }

    @Test
    void keepsTheEncodingSetByTheCaller() throws Exception {
        fetch(Map.of("accept-encoding", "identity"));
        assertEquals(List.of("identity"), acceptEncoding);
    }

    @Test
    void acceptsAnEmptyCompressedReply() throws Exception {
        reply = new byte[0];
        fetch(null);
    }
}
