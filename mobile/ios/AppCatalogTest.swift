import Foundation

@main enum AppCatalogTest {
    static func main() {
        var c = AppCatalog()
        let names = #"["Jogo.app","Editor.app"]"#
        func state(_ result: String = "state", _ index: Int = -1, _ running: [Int] = [0,1], _ owned: [Int] = [0]) -> String {
            #"{"v":1,"running":\#(running),"owned":\#(owned),"result":"\#(result)","index":\#(index)}"#
        }
        c.receive(names)
        precondition(c.names.isEmpty && c.availability.notice == nil)
        c.authorize(false)
        c.receive(names)
        precondition(c.names.isEmpty && c.availability == .unavailable)
        c.authorize(true)
        c.checkDelivery()
        precondition(c.availability == .delayed)
        c.receive("[]")
        precondition(c.availability == .empty)
        c.receive(state())
        precondition(c.names.isEmpty && !c.hasStatus)
        c.receive(names)
        precondition(c.request(1,close:true) == nil && c.request(2) == nil)
        c.submit(c.request(1)!) { $0 == 1 && !$1 }
        precondition(c.pending == nil && c.message.contains("Confira"))
        for bad in [state("state",-1,[2],[]), state("state",-1,[1],[0]), state("unknown",0),
                    state("state",-1,[0,0],[0]), state("opened",-1), #"[""]"#,
                    String(repeating:" ",count:4097), #"["a\nb"]"#] {
            c.receive(bad)
            precondition(!c.hasStatus && c.names.count == 2)
        }
        c.receive(state())
        precondition(c.request(1,close:true) == nil && c.request(-1) == nil)
        c.receive(state("state", -1, [], [0]))
        precondition(c.request(0,close:true) == nil)
        c.receive(state())
        c.receive(#"["test\u202eexe"]"#)
        precondition(c.names == ["Jogo.app","Editor.app"] && c.owned.isEmpty)
        c.receive(state())
        let close = c.request(0,close:true)!
        c.submit(close) { $0 == 0 && $1 }
        precondition(c.pending != nil && c.request(0) == nil)
        c.receive(state("resumed",1))
        c.receive(state("closing",0))
        precondition(c.pending != nil)
        c.receive(state("closed",0,[1],[]))
        precondition(c.pending == nil && c.request(0,close:true) == nil)
        c.submit(close) { _,_ in fatalError() }
        c.receive(state())
        let stale = c.request(0,close:true)!
        c.receive(names)
        c.receive(state())
        c.submit(stale) { _,_ in fatalError() }
        let action = c.request(0)!
        c.submit(action) { _,_ in true }
        c.expire(stale.id)
        precondition(c.pending != nil)
        c.expire(action.id)
        precondition(c.pending == nil && c.message.contains("Sem resposta"))
        c.submit(c.request(1)!) { _,_ in false }
        precondition(c.pending == nil && c.message.contains("enviar"))
        c.submit(c.request(0)!) { _,_ in true }
        c.receive(state("denied",0))
        precondition(c.pending == nil && c.message.contains("recusou"))
        c.authorize(false)
        c.receive(names)
        c.receive(state())
        precondition(c.names.isEmpty && c.owned.isEmpty && c.pending == nil)
        print("OK catalog status, legacy host, index bounds, ownership, denial, timeout and stale actions")
    }
}
