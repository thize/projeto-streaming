import Foundation

// Bonjour complements the UDP discovery used by Windows. Addresses are
// suggestions only. The QUIC peer still has to prove its pinned identity.
final class Discovery: NSObject, NetServiceBrowserDelegate, NetServiceDelegate {
    private let browser = NetServiceBrowser()
    private var services: [NetService] = []
    private var addresses: [ObjectIdentifier: String] = [:]
    var change: (([String]) -> Void)?

    func start() {
        stop()
        browser.delegate = self
        browser.searchForServices(ofType: "_stream-lan._udp.", inDomain: "local.")
    }
    func stop() {
        browser.stop()
        services.forEach { $0.stop(); $0.delegate = nil }
        services.removeAll()
        addresses.removeAll()
        change?([])
    }
    func netServiceBrowser(_ browser: NetServiceBrowser, didFind service: NetService, moreComing: Bool) {
        guard services.count < 128 else { return }
        services.append(service)
        service.delegate = self
        service.resolve(withTimeout: 4)
    }
    func netServiceBrowser(_ browser: NetServiceBrowser, didRemove service: NetService, moreComing: Bool) {
        for item in services where item == service {
            addresses.removeValue(forKey: ObjectIdentifier(item))
            item.stop()
            item.delegate = nil
        }
        services.removeAll { $0 == service }
        change?(Array(addresses.values))
    }
    func netServiceDidResolveAddress(_ sender: NetService) {
        guard sender.port == 4343, let txt = sender.txtRecordData() else { return }
        let fields = NetService.dictionary(fromTXTRecord:txt)
        guard let data = fields["ipv4"] ?? fields["ipv6"],
              let ip = String(data:data,encoding:.utf8), !ip.utf8.contains(0),
              let resolved = sender.addresses,
              Self.matches(ip,resolved) else { return }
        addresses[ObjectIdentifier(sender)] = ip
        change?(Array(addresses.values))
    }
    private static func localV4(_ v4: in_addr) -> Bool {
        withUnsafeBytes(of:v4) { bytes in
            bytes[0] == 10 ||
            (bytes[0] == 172 && (16...31).contains(bytes[1])) ||
            (bytes[0] == 192 && bytes[1] == 168) ||
            (bytes[0] == 100 && (64...127).contains(bytes[1]))
        }
    }

    // Same rule as `lan::routable`: a typed address may be local, a tunnel or public,
    // with an optional port. Bonjour stays restricted to local addresses in `matches`.
    static func validDestination(_ raw: String) -> Bool {
        let value = raw.trimmingCharacters(in:.whitespacesAndNewlines)
        guard !value.isEmpty, !value.utf8.contains(0) else { return false }
        func validPort(_ port: Substring) -> Bool {
            port.utf8.allSatisfy { (48...57).contains($0) } && (UInt16(port) ?? 0) > 0
        }
        var host = value
        let bracketed = value.first == "["
        if bracketed {
            guard let end = value.firstIndex(of:"]") else { return false }
            let suffix = value[value.index(after:end)...]
            guard suffix.first == ":", validPort(suffix.dropFirst()) else { return false }
            host = String(value[value.index(after:value.startIndex)..<end])
        } else if let index = value.firstIndex(of:":"), index == value.lastIndex(of:":") {
            guard validPort(value[value.index(after:index)...]) else { return false }
            host = String(value[..<index])
        }
        var v4 = in_addr()
        if !bracketed, inet_pton(AF_INET,host,&v4) == 1 {
            return withUnsafeBytes(of:v4) { bytes in
                !bytes.allSatisfy { $0 == 0 } && !bytes.allSatisfy { $0 == 255 } &&
                !(224...239).contains(bytes[0]) && !(bytes[0] == 169 && bytes[1] == 254)
            }
        }
        var v6 = in6_addr()
        guard inet_pton(AF_INET6,host,&v6) == 1 else { return false }
        return withUnsafeBytes(of:v6) { bytes in
            let mapped = bytes.prefix(10).allSatisfy { $0 == 0 } && bytes[10] == 0xff && bytes[11] == 0xff
            return !bytes.allSatisfy { $0 == 0 } && bytes[0] != 0xff &&
                !(bytes[0] == 0xfe && bytes[1] & 0xc0 == 0x80) && !mapped
        }
    }

    static func matches(_ ip:String,_ resolved:[Data]) -> Bool {
        guard !ip.utf8.contains(0) else { return false }
        var v4 = in_addr()
        if inet_pton(AF_INET,ip,&v4) == 1 {
            guard localV4(v4) else { return false }
            return resolved.contains { blob in
                guard blob.count >= MemoryLayout<sockaddr_in>.size else { return false }
                let endpoint = blob.withUnsafeBytes { $0.loadUnaligned(as: sockaddr_in.self) }
                return endpoint.sin_family == AF_INET && endpoint.sin_addr.s_addr == v4.s_addr
            }
        }
        var v6 = in6_addr()
        guard inet_pton(AF_INET6,ip,&v6) == 1,
              withUnsafeBytes(of:v6,{ $0[0] & 0xfe == 0xfc }) else { return false }
        return resolved.contains { blob in
            guard blob.count >= MemoryLayout<sockaddr_in6>.size else { return false }
            var endpoint = blob.withUnsafeBytes { $0.loadUnaligned(as:sockaddr_in6.self) }
            return endpoint.sin6_family == AF_INET6 && memcmp(&endpoint.sin6_addr,&v6,MemoryLayout<in6_addr>.size) == 0
        }
    }
}
