import Foundation

@main enum ProfileTest {
    static func main() {
        let suite = "local.stream.test." + UUID().uuidString
        let defaults = UserDefaults(suiteName:suite)!
        defer { defaults.removePersistentDomain(forName:suite) }
        var store = ComputerProfiles(defaults)
        let ip = "fd12::a"
        precondition(store[ip].title == ip && store[ip].audio == nil)
        store.save(ComputerProfile(ip:ip,name:"  Sala\n\u{202E}  ",audio:false,absolute:true,mac:"02:11:22:33:44:55"))
        store.save(ComputerProfile(ip:"10.1.0.2",name:"Estúdio",audio:true))
        let other = ComputerProfiles(defaults)
        precondition(other[ip].name == "Sala" && other[ip].audio == false && other[ip].absolute == true && other[ip].mac == "02:11:22:33:44:55")
        precondition(other["10.1.0.2"].audio == true && other["10.1.0.2"].absolute == nil && other["10.1.0.2"].mac.isEmpty)
        let legacyJSON = Data("{\"192.168.1.9\":{\"ip\":\"192.168.1.9\",\"name\":\"Legado\"}}".utf8)
        let decodedLegacy = try! JSONDecoder().decode([String:ComputerProfile].self, from: legacyJSON)
        precondition(decodedLegacy["192.168.1.9"]?.name == "Legado" && decodedLegacy["192.168.1.9"]?.mac == "")
        store.save(ComputerProfile(ip:ip,name:String(repeating:"á",count:100)))
        precondition(store[ip].name.count == 48)
        store.save(ComputerProfile(ip:ip))
        precondition(ComputerProfiles(defaults).entries.count == 1 && store[ip].title == ip)
        defaults.set(Data([0,1,2]),forKey:"local.stream.computers.v1")
        precondition(ComputerProfiles(defaults).entries.isEmpty)
        print("Computer profile isolation, reset, persistence and validation passed")
    }
}
