import Compression
import Foundation
import IrohLib

/// The encrypted connection to the computer. What the messages mean is up to src/phone/link.ts;
/// how they are framed is the same as in src/shared/frames.ts.
@MainActor
final class Line {
    var onText: (String) async -> Void = { _ in }
    var onClosed: (String) -> Void = { _ in }

    private static let alpn = Data("ccxt-app/remote/1".utf8)
    private static let largest = 40 << 20

    private var endpoint: Endpoint?
    private var connection: Connection?
    private var stream: BiStream?
    /// Counts connections, so that nothing from an earlier one is taken for the current.
    private var turn = 0
    private var last: Task<Void, Error>?

    func connect(_ ticket: String) async throws {
        close()
        let mine = turn
        let address = try EndpointTicket.parse(str: ticket).endpointAddr()
        let endpoint = try await open()
        let connection = try await endpoint.connect(addr: address, alpn: Self.alpn)
        guard mine == turn else { return Self.hangUp(connection) }
        self.connection = connection // from here on close() ends it
        let stream = try await connection.openBi()
        guard mine == turn else { return }
        self.stream = stream
        Task { await read(connection, stream.recv(), mine) }
    }

    /// Calls keep their order: each waits for the one before.
    func send(_ text: String) async throws {
        guard let stream else { throw Problem("Not connected") }
        let before = last
        let sending = Task {
            _ = try? await before?.value
            try await stream.send().writeAll(buf: Self.pack(text))
        }
        last = sending
        try await sending.value
    }

    func close() {
        turn += 1
        if let connection { Self.hangUp(connection) }
        connection = nil
        stream = nil
        last = nil
    }

    /// iOS takes the sockets of a sleeping app away, so the next connection starts with new ones.
    func sleep() async {
        close()
        let old = endpoint
        endpoint = nil
        try? await old?.close()
    }

    private func open() async throws -> Endpoint {
        if let endpoint { return endpoint }
        let key = Saved.key.read()
        let fresh = try await Endpoint.bind(options: EndpointOptions(preset: presetN0(), secretKey: key))
        if key == nil { try Saved.key.write(fresh.secretKey().toBytes()) }
        if let endpoint { // another call was quicker
            try? await fresh.close()
            return endpoint
        }
        endpoint = fresh
        return fresh
    }

    private func read(_ connection: Connection, _ from: RecvStream, _ mine: Int) async {
        do {
            while mine == turn {
                let head = [UInt8](try await from.readExact(size: 5))
                let size = head[0..<4].reduce(0) { $0 << 8 | Int($1) }
                guard size <= Self.largest else { throw Problem("A message was too large") }
                let body = size > 0 ? try await from.readExact(size: UInt32(size)) : Data()
                let text = String(decoding: head[4] == 1 ? try Self.unpack(body) : body, as: UTF8.self)
                if mine == turn { await onText(text) }
            }
        } catch {
            guard mine == turn else { return }
            Self.hangUp(connection) // does nothing when the computer already hung up
            let why = await connection.closed()
            guard mine == turn else { return }
            close()
            onClosed(why.firstMatch(of: #/closed by peer: (\w+)/#).map { String($0.1) } ?? "")
        }
    }

    private static func hangUp(_ connection: Connection) { try? connection.close(errorCode: 0, reason: Data("quit".utf8)) }

    private static func pack(_ text: String) throws -> Data {
        let raw = Data(text.utf8)
        let small = raw.count > 600
        let body = small ? try (raw as NSData).compressed(using: .zlib) as Data : raw // Apple's "zlib" is plain deflate
        var frame = Data()
        withUnsafeBytes(of: UInt32(body.count).bigEndian) { frame.append(contentsOf: $0) }
        frame.append(small ? 1 : 0)
        return frame + body
    }
    private static func unpack(_ body: Data) throws -> Data {
        var out = Data()
        let filter = try OutputFilter(.decompress, using: .zlib) { chunk in
            guard let chunk else { return }
            guard out.count + chunk.count <= largest else { throw Problem("A message was too large") }
            out.append(chunk)
        }
        try filter.write(body)
        try filter.finalize()
        return out
    }
}
