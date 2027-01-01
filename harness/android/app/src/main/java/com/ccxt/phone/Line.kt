package com.ccxt.phone

import computer.iroh.BiStream
import computer.iroh.Connection
import computer.iroh.Endpoint
import computer.iroh.EndpointOptions
import computer.iroh.EndpointTicket
import computer.iroh.RecvStream
import computer.iroh.presetN0
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.util.zip.Deflater
import java.util.zip.Inflater
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/**
 * The encrypted connection to the computer. What the messages mean is up to src/phone/link.ts;
 * how they are framed is the same as in src/shared/frames.ts. Used from the main thread only.
 */
class Line(private val scope: CoroutineScope, private val key: Saved, private val onText: suspend (String) -> Unit, private val onClosed: (String) -> Unit) {
    private var endpoint: Endpoint? = null
    private var connection: Connection? = null
    private var stream: BiStream? = null
    /** Counts connections, so that nothing from an earlier one is taken for the current. */
    private var turn = 0
    private val opening = Mutex()
    private var sending = Mutex() // it is fair, so calls keep their order

    suspend fun connect(ticket: String) {
        close()
        val mine = turn
        val address = EndpointTicket.fromString(ticket).endpointAddr()
        val connection = open().connect(address, ALPN)
        if (mine != turn) return hangUp(connection)
        this.connection = connection // from here on close() ends it
        val stream = connection.openBi()
        if (mine != turn) return
        this.stream = stream
        scope.launch { read(connection, stream.recv(), mine) }
    }

    suspend fun send(text: String) {
        val stream = this.stream ?: throw Problem("Not connected")
        sending.withLock {
            val frame = withContext(Dispatchers.Default) { pack(text) }
            stream.send().writeAll(frame)
        }
    }

    fun close() {
        turn++
        connection?.let(::hangUp)
        connection = null
        stream = null
        sending = Mutex()
    }

    /** Android takes the network from a sleeping app, so the next connection starts with a new endpoint. */
    suspend fun sleep() {
        close()
        opening.withLock {
            val old = endpoint
            endpoint = null
            runCatching { old?.shutdown() }
        }
    }

    private suspend fun open(): Endpoint = opening.withLock {
        endpoint ?: run {
            val known = key.read()
            val fresh = Endpoint.bind(EndpointOptions(preset = presetN0(), secretKey = known))
            if (known == null) key.write(fresh.secretKey().toBytes())
            endpoint = fresh
            fresh
        }
    }

    private suspend fun read(connection: Connection, from: RecvStream, mine: Int) {
        try {
            while (mine == turn) {
                val head = ByteBuffer.wrap(from.readExact(5u))
                val size = head.getInt()
                val packed = head.get() == 1.toByte()
                if (size !in 0..LARGEST) throw Problem("A message was too large")
                val body = if (size > 0) from.readExact(size.toUInt()) else ByteArray(0)
                val text = withContext(Dispatchers.Default) { (if (packed) unpack(body) else body).decodeToString() }
                if (mine == turn) onText(text)
            }
        } catch (_: Exception) {
            if (mine != turn) return
            val why = connection.closeReason().orEmpty() // before close(), which would replace what the computer said
            close()
            onClosed(Regex("closed by peer: (\\w+)").find(why)?.groupValues?.get(1).orEmpty())
        }
    }

    private fun hangUp(connection: Connection) {
        runCatching { connection.close(0, "quit".encodeToByteArray()) }
    }

    companion object {
        private val ALPN = "ccxt-app/remote/1".encodeToByteArray()
        private const val LARGEST = 40 shl 20

        private fun pack(text: String): ByteArray {
            val raw = text.encodeToByteArray()
            val small = raw.size > 600
            val body = if (small) deflate(raw) else raw
            return ByteBuffer.allocate(5 + body.size).putInt(body.size).put(if (small) 1 else 0).put(body).array()
        }
        private fun deflate(raw: ByteArray): ByteArray {
            val worker = Deflater(3, true)
            val out = ByteArrayOutputStream()
            val part = ByteArray(32 shl 10)
            worker.setInput(raw)
            worker.finish()
            while (!worker.finished()) out.write(part, 0, worker.deflate(part))
            worker.end()
            return out.toByteArray()
        }
        private fun unpack(body: ByteArray): ByteArray {
            val worker = Inflater(true)
            try {
                val out = ByteArrayOutputStream(body.size * 4)
                val part = ByteArray(64 shl 10)
                worker.setInput(body)
                while (!worker.finished()) {
                    val n = worker.inflate(part)
                    if (n == 0 && (worker.needsInput() || worker.needsDictionary())) throw Problem("A message was damaged")
                    if (out.size() + n > LARGEST) throw Problem("A message was too large")
                    out.write(part, 0, n)
                }
                return out.toByteArray()
            } finally {
                worker.end()
            }
        }
    }
}

class Problem(text: String) : Exception(text)
