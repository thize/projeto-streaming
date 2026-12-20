import Foundation

struct StreamAddress {
    let host: String
    let record: String
    var endpoint: String { host.contains(":") ? "[\(host)]:4343" : host + ":4343" }
    var isLoopback: Bool { host == "::1" || host.hasPrefix("127.") }
    var isLocal: Bool {
        if isLoopback || isV6 { return true }
        let bytes = host.split(separator: ".").compactMap { UInt8($0) }
        guard bytes.count == 4 else { return false }
        return bytes[0] == 10 ||
            (bytes[0] == 172 && (16...31).contains(bytes[1])) ||
            (bytes[0] == 192 && bytes[1] == 168) ||
            (bytes[0] == 100 && (64...127).contains(bytes[1]))
    }
    var isV6: Bool { host.contains(":") }

    init?(_ raw: String) {
        guard !raw.utf8.contains(0) else { return nil }
        var v4 = in_addr()
        if inet_pton(AF_INET,raw,&v4) == 1, v4.s_addr != 0 {
            host = raw
            record = "pc-" + raw.replacingOccurrences(of:".",with:"-")
            return
        }
        var v6 = in6_addr()
        guard inet_pton(AF_INET6,raw,&v6) == 1 else { return nil }
        let bytes = withUnsafeBytes(of:v6) { Array($0) }
        var result = [CChar](repeating:0,count:Int(INET6_ADDRSTRLEN))
        guard inet_ntop(AF_INET6,&v6,&result,socklen_t(result.count)) != nil else { return nil }
        let canonical = String(cString:result)
        guard canonical == "::1" || bytes[0] & 0xfe == 0xfc else { return nil }
        host = canonical
        record = "pc6-" + bytes.map { String(format:"%02x",$0) }.joined()
    }
}
