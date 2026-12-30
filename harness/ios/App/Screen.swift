import LocalAuthentication
import UIKit
import WebKit

/// Shows the interface that the desktop app has too, and does for it what a web page cannot:
/// the encrypted line, the Keychain, the camera and Face ID. The other half is src/phone/bridge.ts.
final class Screen: UIViewController, WKScriptMessageHandlerWithReply, WKNavigationDelegate, WKUIDelegate {
    private let line = Line()
    private let files = Files()
    private let cover = UIView()
    private let unlock = UIButton(configuration: .filled())
    private var web: WKWebView!
    private var asleepSince: Date?
    private let start = URL(string: "app://ui/phone.html")!

    override func viewDidLoad() {
        super.viewDidLoad()
        Saved.clearAfterReinstall()
        let back = UIColor { $0.userInterfaceStyle == .light ? UIColor(red: 0.91, green: 0.93, blue: 0.94, alpha: 1) : UIColor(red: 0.055, green: 0.075, blue: 0.094, alpha: 1) }
        view.backgroundColor = back

        let settings = WKWebViewConfiguration()
        settings.websiteDataStore = .nonPersistent()
        settings.setURLSchemeHandler(files, forURLScheme: "app")
        settings.setURLSchemeHandler(files, forURLScheme: "panel")
        settings.userContentController.addScriptMessageHandler(self, contentWorld: .page, name: "native")
        // Content rules do not cover WebRTC, which could carry data out of a panel.
        settings.userContentController.addUserScript(WKUserScript(source: "for (const k of ['RTCPeerConnection', 'webkitRTCPeerConnection']) Object.defineProperty(window, k, { value: undefined });", injectionTime: .atDocumentStart, forMainFrameOnly: false))
        web = WKWebView(frame: .zero, configuration: settings)
        web.navigationDelegate = self
        web.uiDelegate = self
        web.isOpaque = false
        web.backgroundColor = back
        web.scrollView.contentInsetAdjustmentBehavior = .never
        web.scrollView.bounces = false
        web.allowsLinkPreview = false
        #if DEBUG
        web.isInspectable = true
        #endif

        cover.backgroundColor = back
        cover.accessibilityViewIsModal = true
        unlock.configuration?.title = "Unlock"
        unlock.addAction(UIAction { [weak self] _ in self?.askToUnlock() }, for: .primaryActionTriggered)
        for (part, parent) in [(web, view), (cover, view), (unlock, cover)] as [(UIView, UIView)] {
            part.translatesAutoresizingMaskIntoConstraints = false
            parent.addSubview(part)
        }
        view.keyboardLayoutGuide.usesBottomSafeArea = false
        for part in [web, cover] as [UIView] {
            NSLayoutConstraint.activate([
                part.topAnchor.constraint(equalTo: view.topAnchor),
                part.leadingAnchor.constraint(equalTo: view.leadingAnchor),
                part.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            ])
        }
        NSLayoutConstraint.activate([
            web.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor), // the text box stays above the keyboard
            cover.bottomAnchor.constraint(equalTo: view.bottomAnchor),
            unlock.centerXAnchor.constraint(equalTo: cover.centerXAnchor),
            unlock.centerYAnchor.constraint(equalTo: cover.centerYAnchor),
        ])

        line.onText = { [weak self] text in await self?.tell("text", text) }
        line.onClosed = { [weak self] why in Task { await self?.tell("closed", why) } }
        lock()
        Task { await load() }
    }

    /// Nothing is shown before the rule that blocks the whole network is in place.
    private func load() async {
        // One exception for each scheme, because these rules know no "a|b".
        let own = ["app", "panel", "data", "blob", "about"].map { #",{"trigger":{"url-filter":"^\#($0):"},"action":{"type":"ignore-previous-rules"}}"# }.joined()
        let rule = #"[{"trigger":{"url-filter":".*"},"action":{"type":"block"}}\#(own)]"#
        guard let list = try? await WKContentRuleListStore.default().compileContentRuleList(forIdentifier: "offline", encodedContentRuleList: rule) else {
            return fatal("The interface could not be opened safely. Restart the app.")
        }
        web.configuration.userContentController.add(list)
        web.load(URLRequest(url: start))
    }
    private func fatal(_ text: String) {
        let alert = UIAlertController(title: nil, message: text, preferredStyle: .alert)
        present(alert, animated: true)
    }

    // MARK: Asleep and awake

    func sleep() {
        asleepSince = .now
        cover.isHidden = false // also what the app switcher shows
        unlock.isHidden = true
        // A little time to say goodbye, so that the computer knows at once.
        farewell = UIApplication.shared.beginBackgroundTask { [weak self] in self?.endFarewell() }
        Task {
            await tell("sleep")
            await line.sleep()
            endFarewell()
        }
    }
    private var farewell = UIBackgroundTaskIdentifier.invalid
    private func endFarewell() {
        UIApplication.shared.endBackgroundTask(farewell)
        farewell = .invalid
    }
    func wake() {
        guard let since = asleepSince else { return } // the first time, right after the start
        let away = Date.now.timeIntervalSince(since)
        asleepSince = nil
        if away > 60 { lock() } else if !locked { cover.isHidden = true } else { askToUnlock() }
        Task { await tell("wake") }
    }

    private var locked = false
    private func lock() {
        // Without a computer there is nothing to protect, and without a passcode nothing to protect it with.
        guard Saved.computer.read() != nil, LAContext().canEvaluatePolicy(.deviceOwnerAuthentication, error: nil) else {
            locked = false
            cover.isHidden = true
            return
        }
        locked = true
        cover.isHidden = false
        view.endEditing(true)
        askToUnlock()
    }
    private func askToUnlock() {
        unlock.isHidden = true
        Task {
            let known = (try? await LAContext().evaluatePolicy(.deviceOwnerAuthentication, localizedReason: "Open your trading desk")) ?? false
            if known { locked = false }
            unlock.isHidden = known
            cover.isHidden = known && asleepSince == nil
        }
    }

    // MARK: What the interface asks for

    private func tell(_ what: String, _ text: String? = nil) async {
        let argument = text.flatMap { try? JSONEncoder().encode($0) }.map { String(decoding: $0, as: UTF8.self) } ?? ""
        // The answer keeps a fast computer from flooding a slow phone. `true` because the call fails on an empty one.
        _ = try? await web.evaluateJavaScript("window.phoneNative?.\(what)(\(argument)); true")
    }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage, replyHandler: @escaping @MainActor @Sendable (Any?, String?) -> Void) {
        // Panels can post here as well. Only the app's own page is heard.
        guard message.frameInfo.isMainFrame, message.frameInfo.securityOrigin.protocol == "app",
              let body = message.body as? [String: Any], let op = body["op"] as? String else { return replyHandler(nil, "Refused") }
        Task {
            do { replyHandler(try await answer(op, body), nil) } catch { replyHandler(nil, error.localizedDescription) }
        }
    }
    private func answer(_ op: String, _ body: [String: Any]) async throws -> Any? {
        switch op {
        case "connect": try await line.connect(body["ticket"] as? String ?? "")
        case "send": try await line.send(body["text"] as? String ?? "")
        case "close": line.close()
        case "panels": files.panels = body["panels"] as? [String: String] ?? [:]
        case "save": try Saved.computer.write((body["computer"] as? String).map { Data($0.utf8) })
        case "scan": return try await scan()
        case "confirm":
            let person = LAContext()
            guard person.canEvaluatePolicy(.deviceOwnerAuthentication, error: nil) else { throw Problem("Set a passcode on this iPhone first. Real money needs it.") }
            return (try? await person.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: body["reason"] as? String ?? "Confirm")) ?? false
        default: throw Problem("Unknown request")
        }
        return nil
    }
    private func scan() async throws -> String {
        #if targetEnvironment(simulator)
        if let code = ProcessInfo.processInfo.environment["PAIR_CODE"] { return code } // it has no camera
        #endif
        return try await Scanner.scan(from: self)
    }

    // MARK: Where the interface may go

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction) async -> WKNavigationActionPolicy {
        guard let url = action.request.url else { return .cancel }
        if action.targetFrame?.isMainFrame == false { return ["panel", "about"].contains(url.scheme) ? .allow : .cancel }
        if url == start { return .allow }
        outside(url, action)
        return .cancel
    }
    func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for action: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
        if let url = action.request.url { outside(url, action) }
        return nil
    }
    /// Links open in the browser, and only those a person tapped in the app itself.
    private func outside(_ url: URL, _ action: WKNavigationAction) {
        if url.scheme == "https", action.sourceFrame.isMainFrame { UIApplication.shared.open(url) }
    }
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        #if targetEnvironment(simulator)
        if ProcessInfo.processInfo.environment["PAIR_CODE"] != nil, Saved.computer.read() == nil {
            webView.evaluateJavaScript("harness.phone.scan().then(harness.phone.pair); true")
        }
        #endif
    }
    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        line.close()
        web.load(URLRequest(url: start))
    }
}
