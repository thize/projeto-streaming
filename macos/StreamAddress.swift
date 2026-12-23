import Foundation

struct StreamAddress {
    let host: String
    let record: String
    var endpoint: String { host.contains(":") ? "[\(host)]:4343" : host + ":4343" }
    var isLoopback: Bool { host == "::1" || host.hasPrefix("127.") }
    var isV6: Bool { host.contains(":") }
    /// 100.64.0.0/10 and fd7a:115c:a1e0::/48.
    var isTailscale: Bool {
        if isV6 {
            var v6 = in6_addr()
            guard inet_pton(AF_INET6, host, &v6) == 1 else { return false }
            return withUnsafeBytes(of: v6) { Array($0.prefix(6)) } == [0xfd, 0x7a, 0x11, 0x5c, 0xa1, 0xe0]
        }
        let bytes = host.split(separator: ".").compactMap { UInt8($0) }
        return bytes.count == 4 && bytes[0] == 100 && (64...127).contains(bytes[1])
    }
    var isLocal: Bool {
        if isLoopback { return true }
        if isV6 {
            let lower = host.lowercased()
            return lower.hasPrefix("fc") || lower.hasPrefix("fd")
        }
        let bytes = host.split(separator: ".").compactMap { UInt8($0) }
        guard bytes.count == 4 else { return false }
        return bytes[0] == 10 ||
            (bytes[0] == 172 && (16...31).contains(bytes[1])) ||
            (bytes[0] == 192 && bytes[1] == 168) ||
            (bytes[0] == 100 && (64...127).contains(bytes[1]))
    }

    init?(_ raw: String) {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, !trimmed.utf8.contains(0) else { return nil }
        let candidate: String
        if trimmed.hasPrefix("["), trimmed.hasSuffix("]"), trimmed.contains(":") {
            candidate = String(trimmed.dropFirst().dropLast())
        } else {
            candidate = trimmed
        }

        var v4 = in_addr()
        if inet_pton(AF_INET, candidate, &v4) == 1 {
            let octets = withUnsafeBytes(of: v4.s_addr) { Array($0) }
            guard octets.count == 4 else { return nil }
            let isUnspecified = octets[0] == 0 && octets[1] == 0 && octets[2] == 0 && octets[3] == 0
            let isBroadcast = octets[0] == 255 && octets[1] == 255 && octets[2] == 255 && octets[3] == 255
            let isMulticast = (octets[0] & 0xf0) == 224
            let isLinkLocal = octets[0] == 169 && octets[1] == 254
            guard !isUnspecified && !isBroadcast && !isMulticast && !isLinkLocal else { return nil }
            host = candidate
            record = "pc-" + candidate.replacingOccurrences(of: ".", with: "-")
            return
        }

        var v6 = in6_addr()
        guard inet_pton(AF_INET6, candidate, &v6) == 1 else { return nil }
        let bytes = withUnsafeBytes(of: v6) { Array($0) }
        guard bytes.count == 16 else { return nil }
        let isUnspecified = bytes.allSatisfy { $0 == 0 }
        let isMulticast = bytes[0] == 0xff
        let isLinkLocal = bytes[0] == 0xfe && (bytes[1] & 0xc0) == 0x80
        let isIpv4Mapped = bytes[0..<10].allSatisfy { $0 == 0 } && bytes[10] == 0xff && bytes[11] == 0xff
        guard !isUnspecified && !isMulticast && !isLinkLocal && !isIpv4Mapped else { return nil }
        var result = [CChar](repeating: 0, count: Int(INET6_ADDRSTRLEN))
        guard inet_ntop(AF_INET6, &v6, &result, socklen_t(result.count)) != nil else { return nil }
        let canonical = String(cString: result)
        host = canonical
        record = "pc6-" + bytes.map { String(format: "%02x", $0) }.joined()
    }
}
