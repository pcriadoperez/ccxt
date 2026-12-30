import AVFoundation
import UIKit

/// The camera, until it sees a QR code that is ours.
final class Scanner: UIViewController, AVCaptureMetadataOutputObjectsDelegate {
    private let session = AVCaptureSession()
    private let queue = DispatchQueue(label: "camera")
    private var preview: AVCaptureVideoPreviewLayer?
    private var done: ((String) -> Void)?

    /// The text of the code, or nothing when the person closes the camera.
    static func scan(from screen: UIViewController) async throws -> String {
        guard await AVCaptureDevice.requestAccess(for: .video) else {
            throw Problem("This app may not use the camera. Allow it in the iPhone's Settings, or paste the code instead.")
        }
        guard let camera = AVCaptureDevice.default(for: .video) else { throw Problem("There is no camera here. Paste the code instead.") }
        let scanner = Scanner()
        let input = try AVCaptureDeviceInput(device: camera)
        let output = AVCaptureMetadataOutput()
        guard scanner.session.canAddInput(input), scanner.session.canAddOutput(output) else { throw Problem("The camera did not start.") }
        scanner.session.addInput(input)
        scanner.session.addOutput(output)
        output.setMetadataObjectsDelegate(scanner, queue: .main)
        output.metadataObjectTypes = [.qr]
        scanner.modalPresentationStyle = .fullScreen
        return await withCheckedContinuation { result in
            scanner.done = { result.resume(returning: $0) }
            screen.present(scanner, animated: true)
        }
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black
        let preview = AVCaptureVideoPreviewLayer(session: session)
        preview.videoGravity = .resizeAspectFill
        view.layer.addSublayer(preview)
        self.preview = preview

        let hint = UILabel()
        hint.text = "Point at the code on your computer"
        hint.font = .preferredFont(forTextStyle: .headline)
        hint.adjustsFontForContentSizeCategory = true
        hint.textColor = .white
        hint.textAlignment = .center
        hint.numberOfLines = 0
        var look = UIButton.Configuration.filled()
        look.title = "Cancel"
        look.baseBackgroundColor = .black.withAlphaComponent(0.6)
        look.baseForegroundColor = .white
        look.contentInsets = .init(top: 14, leading: 28, bottom: 14, trailing: 28)
        let cancel = UIButton(configuration: look, primaryAction: UIAction { [weak self] _ in self?.finish("") })
        for part in [hint, cancel] {
            part.translatesAutoresizingMaskIntoConstraints = false
            view.addSubview(part)
        }
        NSLayoutConstraint.activate([
            hint.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: 24),
            hint.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 24),
            hint.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -24),
            cancel.centerXAnchor.constraint(equalTo: view.centerXAnchor),
            cancel.bottomAnchor.constraint(equalTo: view.safeAreaLayoutGuide.bottomAnchor, constant: -24),
        ])
        queue.async { [session] in session.startRunning() }
    }
    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        preview?.frame = view.bounds
    }
    func metadataOutput(_ output: AVCaptureMetadataOutput, didOutput objects: [AVMetadataObject], from connection: AVCaptureConnection) {
        let codes = objects.compactMap { ($0 as? AVMetadataMachineReadableCodeObject)?.stringValue }
        if let ours = codes.first(where: { $0.hasPrefix("ccxt-app:") }) { finish(ours) }
    }
    private func finish(_ text: String) {
        guard let done else { return }
        self.done = nil
        queue.async { [session] in session.stopRunning() }
        dismiss(animated: true) { done(text) }
    }
}
