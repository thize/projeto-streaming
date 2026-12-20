import Foundation

@main enum ProfileTest {
    static func main() {
        let suite = "local.stream.test." + UUID().uuidString
        let defaults = UserDefaults(suiteName:suite)!
        defer { defaults.removePersistentDomain(forName:suite) }
        var store = ComputerProfiles(defaults)
        let ip = "fd12::a"
        precondition(store[ip].title == ip && store[ip].audio == nil)
        store.save(ComputerProfile(ip:ip,name:"  Sala\n\u{202E}  ",audio:false,absolute:true))
        store.save(ComputerProfile(ip:"10.1.0.2",name:"Estúdio",audio:true))
        let other = ComputerProfiles(defaults)
        precondition(other[ip].name == "Sala" && other[ip].audio == false && other[ip].absolute == true)
        precondition(other["10.1.0.2"].audio == true && other["10.1.0.2"].absolute == nil)
        store.save(ComputerProfile(ip:ip,name:String(repeating:"á",count:100)))
        precondition(store[ip].name.count == 48)
        store.save(ComputerProfile(ip:ip))
        precondition(ComputerProfiles(defaults).entries.count == 1 && store[ip].title == ip)
        defaults.set(Data([0,1,2]),forKey:"local.stream.computers.v1")
        precondition(ComputerProfiles(defaults).entries.isEmpty)
        print("Computer profile isolation, reset, persistence and validation passed")
    }
}
