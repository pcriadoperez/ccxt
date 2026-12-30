import UIKit
import WebKit

/// Serves the interface from the app itself, and the panels the AI wrote from memory. Neither may load anything from the network.
final class Files: NSObject, WKURLSchemeHandler {
    var panels: [String: String] = [:]

    private static let app = "default-src 'none'; script-src app:; style-src app: 'unsafe-inline'; font-src app:; img-src app: data: blob:; frame-src panel:; connect-src 'none'; base-uri 'none'; form-action 'none'"
    /// The same rules as PANEL_CSP in src/main/panel.ts.
    private static let panel = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; font-src data:; connect-src 'none'; form-action 'none'; base-uri 'none'"
    private static let types = ["html": "text/html; charset=utf-8", "js": "text/javascript", "css": "text/css", "woff2": "font/woff2"]

    func webView(_ webView: WKWebView, start task: WKURLSchemeTask) {
        guard let url = task.request.url else { return }
        if url.scheme == "panel" {
            return answer(task, url, panels[url.host() ?? ""].map { Data($0.utf8) }, Self.types["html"]!, Self.panel)
        }
        let name = url.lastPathComponent // the interface is one flat folder
        if name == "start.js" { return answer(task, url, Self.start(), Self.types["js"]!, Self.app) }
        let file = Bundle.main.resourceURL!.appending(path: "ui").appending(path: name)
        answer(task, url, try? Data(contentsOf: file), Self.types[url.pathExtension] ?? "application/octet-stream", Self.app)
    }
    func webView(_ webView: WKWebView, stop task: WKURLSchemeTask) {}

    /// What the interface has to know first. bridge.ts reads it as `phoneStart`.
    private static func start() -> Data {
        var values = ["name": UIDevice.current.name]
        values["computer"] = Saved.computer.read().map { String(decoding: $0, as: UTF8.self) }
        return Data("window.phoneStart = ".utf8) + ((try? JSONEncoder().encode(values)) ?? Data("{}".utf8))
    }

    private func answer(_ task: WKURLSchemeTask, _ url: URL, _ data: Data?, _ type: String, _ rules: String) {
        let headers = ["Content-Type": type, "Content-Security-Policy": rules, "Cache-Control": "no-store"]
        task.didReceive(HTTPURLResponse(url: url, statusCode: data == nil ? 404 : 200, httpVersion: "HTTP/1.1", headerFields: headers)!)
        task.didReceive(data ?? Data())
        task.didFinish()
    }
}
