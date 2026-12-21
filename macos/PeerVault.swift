import Foundation
import Security

// Credentials travel only through inherited pipes. No secret appears in argv.
guard CommandLine.arguments.count == 3 else { exit(2) }
let op = CommandLine.arguments[1]
let account = CommandLine.arguments[2]
guard account.utf8.count <= 72 else { exit(2) }
var q: [String: Any] = [
    kSecClass as String: kSecClassGenericPassword,
    kSecAttrService as String: "local.stream.pair.v1",
    kSecAttrAccount as String: account
]
switch op {
case "list":
    q.removeValue(forKey:kSecAttrAccount as String)
    q[kSecReturnAttributes as String] = true
    q[kSecMatchLimit as String] = kSecMatchLimitAll
    var value: CFTypeRef?
    let status = SecItemCopyMatching(q as CFDictionary, &value)
    if status == errSecItemNotFound { print("[]"); exit(0) }
    guard status == errSecSuccess, let rows = value as? [[String:Any]] else { exit(5) }
    let names = rows.compactMap { $0[kSecAttrAccount as String] as? String }.filter { $0.hasPrefix("host-") }
    FileHandle.standardOutput.write(try JSONSerialization.data(withJSONObject:names))
case "add":
    let data = FileHandle.standardInput.readDataToEndOfFile()
    guard (1...16384).contains(data.count) else { exit(3) }
    q[kSecValueData as String] = data
    q[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
    if SecItemAdd(q as CFDictionary, nil) != errSecSuccess { exit(4) }
case "read":
    q[kSecReturnData as String] = true
    q[kSecMatchLimit as String] = kSecMatchLimitOne
    var value: CFTypeRef?
    let status = SecItemCopyMatching(q as CFDictionary, &value)
    if status == errSecItemNotFound { exit(7) }
    guard status == errSecSuccess,
          let data = value as? Data else { exit(5) }
    FileHandle.standardOutput.write(data)
case "delete":
    let status = SecItemDelete(q as CFDictionary)
    if status != errSecSuccess && status != errSecItemNotFound { exit(6) }
default: exit(2)
}
