import CryptoKit
import Foundation
import Security

struct SharedPosition: Codable, Equatable {
    let id: String
    let selection: NSRange
    let editing: Bool
}

struct SyncStore {
    struct Record: Codable {
        var checkpoint: Data
        let position: SharedPosition?
    }

    let directory: URL
    let account: String
    var file: URL { directory.appendingPathComponent("Session") }

    init(directory: URL = URL.applicationSupportDirectory.appendingPathComponent("Sync"),
         account: String = "notebook") {
        self.directory = directory
        self.account = account
    }

    private func key(create: Bool) throws -> SymmetricKey {
        var query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: "com.omacus.sync.v1",
            kSecAttrAccount as String: account,
            kSecAttrSynchronizable as String: false
        ]
        var result: CFTypeRef?
        var lookup = query
        lookup[kSecReturnData as String] = true
        lookup[kSecReturnAttributes as String] = true
        let status = SecItemCopyMatching(lookup as CFDictionary, &result)
        if status == errSecItemNotFound && create {
            let fresh = SymmetricKey(size: .bits256)
            query[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
            query[kSecValueData as String] = fresh.withUnsafeBytes { Data($0) }
            guard SecItemAdd(query as CFDictionary, nil) == errSecSuccess else {
                throw SyncFailure.protection
            }
            return fresh
        }
        guard status == errSecSuccess, let item = result as? [String: Any],
              item[kSecAttrAccessible as String] as? String == kSecAttrAccessibleWhenUnlockedThisDeviceOnly as String,
              let bytes = item[kSecValueData as String] as? Data, bytes.count == 32 else {
            throw SyncFailure.protection
        }
        return SymmetricKey(data: bytes)
    }

    func read() throws -> Data? {
        do {
            return try Data(contentsOf: file)
        } catch CocoaError.fileReadNoSuchFile {
            return nil
        } catch {
            throw SyncFailure.protection
        }
    }

    func open(_ sealed: Data) throws -> Data {
        do {
            return try AES.GCM.open(AES.GCM.SealedBox(combined: sealed), using: key(create: false))
        } catch {
            throw SyncFailure.protection
        }
    }

    func record(_ sealed: Data) throws -> Record {
        var plain = try open(sealed)
        if !plain.starts(with: "bplist00".utf8) { return Record(checkpoint: plain, position: nil) }
        defer { plain.resetBytes(in: 0..<plain.count) }
        guard let record = try? PropertyListDecoder().decode(Record.self, from: plain) else {
            throw SyncFailure.protection
        }
        return record
    }

    func save(_ checkpoint: Data, position: SharedPosition? = nil, replacing previous: Data?) throws -> Data {
        guard try read() == previous else { throw SyncFailure.stale }
        do {
            let key = try key(create: previous == nil)
            if let previous {
                _ = try AES.GCM.open(AES.GCM.SealedBox(combined: previous), using: key)
            }
            var plain = checkpoint
            if let position {
                let encoder = PropertyListEncoder()
                encoder.outputFormat = .binary
                plain = try encoder.encode(Record(checkpoint: checkpoint, position: position))
            }
            defer { if position != nil { plain.resetBytes(in: 0..<plain.count) } }
            guard let bytes = try AES.GCM.seal(plain, using: key).combined else {
                throw SyncFailure.protection
            }
            var url = directory
            try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true,
                                                     attributes: [.protectionKey: FileProtectionType.complete])
            var values = URLResourceValues()
            values.isExcludedFromBackup = true
            try url.setResourceValues(values)
            try bytes.write(to: file, options: [.atomic, .completeFileProtection])
            return bytes
        } catch {
            throw SyncFailure.protection
        }
    }
}
