import Foundation
import Security

/// This phone's key and the computer it belongs to. They stay in this phone's Keychain and never go into a backup.
enum Saved: String {
    case key, computer

    private var query: [CFString: Any] {
        [kSecClass: kSecClassGenericPassword, kSecAttrService: "remote", kSecAttrAccount: rawValue]
    }
    func read() -> Data? {
        var found: CFTypeRef?
        let ask = query.merging([kSecReturnData: true]) { $1 }
        return SecItemCopyMatching(ask as CFDictionary, &found) == errSecSuccess ? found as? Data : nil
    }
    func write(_ data: Data?) throws {
        SecItemDelete(query as CFDictionary)
        guard let data else { return }
        let item = query.merging([kSecValueData: data, kSecAttrAccessible: kSecAttrAccessibleWhenUnlockedThisDeviceOnly]) { $1 }
        let status = SecItemAdd(item as CFDictionary, nil)
        guard status == errSecSuccess else { throw Problem("The Keychain did not accept this phone's key (\(status)).") }
    }
    /// The Keychain outlives a deleted app. Whoever installs it again starts fresh.
    static func clearAfterReinstall() {
        guard !UserDefaults.standard.bool(forKey: "installed") else { return }
        try? Saved.key.write(nil)
        try? Saved.computer.write(nil)
        UserDefaults.standard.set(true, forKey: "installed")
    }
}

struct Problem: LocalizedError {
    let errorDescription: String?
    init(_ text: String) { errorDescription = text }
}
