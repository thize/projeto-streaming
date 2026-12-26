import Foundation

@main
enum DiscoveryTest {
    static func record(_ ip: String) -> Data {
        if ip.contains(":") {
            var address = sockaddr_in6()
            address.sin6_family = sa_family_t(AF_INET6)
            precondition(inet_pton(AF_INET6, ip, &address.sin6_addr) == 1)
            return withUnsafeBytes(of: address) { Data($0) }
        }
        var address = sockaddr_in()
        address.sin_family = sa_family_t(AF_INET)
        precondition(inet_pton(AF_INET, ip, &address.sin_addr) == 1)
        return withUnsafeBytes(of: address) { Data($0) }
    }

    static func main() {
        for ip in ["10.0.0.1", "172.16.1.3", "172.31.0.1", "192.168.1.2",
                   "100.64.0.1", "100.127.0.1", "fc00::1", "fdff::1"] {
            let address = record(ip)
            precondition(Discovery.matches(ip, [Data(), address]))
            precondition(!Discovery.matches(ip, [address.dropLast()]))
            precondition(!Discovery.matches(ip + "\0extra", [address]))
        }
        for ip in ["127.0.0.1", "172.32.1.3", "100.63.1.1", "100.128.1.1", "192.0.2.1",
                   "::1", "::", "fe80::1", "2001:db8::1", "::ffff:10.0.0.1"] {
            precondition(!Discovery.matches(ip, [record(ip)]))
        }
        for address in [" 192.168.1.3 ", "127.0.0.1", "100.127.0.1:65535", "::1",
                        "fd12::10", "[fd12::10]:4343", "[::1]:1", "172.31.255.255", "8.8.8.8",
                        "203.0.113.42:4343", "100.128.0.1", "2001:db8::1", "[2804:14d:5c60::10]:4343"] {
            precondition(Discovery.validDestination(address), address)
        }
        for address in ["", "0.0.0.0", "169.254.1.1", "224.0.0.1", "239.255.255.255", "255.255.255.255",
                        "fe80::1", "febf::1", "ff02::1", "host", "::", "10.0.0.1:0", "8.8.8.8:0",
                        "10.0.0.1:65536", "[::1]", "[127.0.0.1]:1", "[::1]:+1", "127.0.0.1\0other",
                        "10.0.0.1\n10.0.0.2", "fd00::1\u{202E}", "::ffff:10.0.0.1"] {
            precondition(!Discovery.validDestination(address), address)
        }
        print("Manual destination and port tests passed")
        let resolved = [record("10.0.0.2"), record("fd00::1")]
        precondition(Discovery.matches("FD00:0::1", resolved))
        precondition(!Discovery.matches("fd00::2", resolved))
        precondition(!Discovery.matches("10.0.0.3", resolved))
        print("Bonjour address tests passed")
    }
}
