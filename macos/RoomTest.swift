import Cocoa

@main struct RoomTest {
    static func main() throws {
        precondition(StreamAddress("10.0.0.5")?.record == "pc-10-0-0-5")
        precondition(StreamAddress("fd00:0:0:0:0:0:0:1")?.endpoint == "[fd00::1]:4343")
        precondition(StreamAddress("FD00::1")?.record == StreamAddress("fd00::1")?.record)
        precondition(StreamAddress("::1")?.isLoopback == true)
        for ip in ["127.0.0.1","10.1.0.1","192.168.0.1","172.31.0.1","100.64.0.1","fd00::1"] {
            precondition(StreamAddress(ip)?.isLocal == true)
        }
        for ip in ["172.32.0.1","100.128.0.1","192.0.2.1"] {
            precondition(StreamAddress(ip)?.isLocal == false)
        }
        for invalid in ["::","ff00::1","fe80::1","2001:db8::1","::ffff:127.0.0.1","127.0.0.1:4343"] {
            precondition(StreamAddress(invalid) == nil)
        }
        let app = NSApplication.shared
        app.setActivationPolicy(.accessory)
        app.appearance = NSAppearance(named:.aqua)
        let args = CommandLine.arguments
        let executable = URL(fileURLWithPath:args[1])
        let output = URL(fileURLWithPath:args[2])
        let loop = args[3] == "[::1]" ? "::1" : "127.0.0.1"
        let parent = NSWindow(contentRect:NSMakeRect(0,0,610,550),styleMask:[.titled],backing:.buffered,defer:false)
        let choices = [RoomPanel.Device(id:"alpha",label:"iPhone · controle",control:true),
                       RoomPanel.Device(id:"viewer",label:"iPad · visualizar",control:false),
                       RoomPanel.Device(id:"beta",label:"Android · controle",control:true)]
        let panel = RoomPanel(devices:choices,address:loop,display:"1",name:"Tela de teste",apps:[],
                              executable:executable,environment:ProcessInfo.processInfo.environment)
        parent.center()
        parent.orderFront(nil)
        panel.present(on:parent)
        defer { panel.dismiss(); parent.orderOut(nil) }
        func spin(_ duration:Double) { RunLoop.current.run(until:Date().addingTimeInterval(duration)) }
        spin(0.35)
        let content = parent.attachedSheet!.contentView!
        let views = content.subviews
        func snapshot(_ name:String) throws {
            content.displayIfNeeded()
            let image = content.bitmapImageRepForCachingDisplay(in:content.bounds)!
            content.cacheDisplay(in:content.bounds,to:image)
            let opaque = NSBitmapImageRep(bitmapDataPlanes:nil,pixelsWide:image.pixelsWide,pixelsHigh:image.pixelsHigh,
                bitsPerSample:8,samplesPerPixel:4,hasAlpha:true,isPlanar:false,colorSpaceName:.deviceRGB,bytesPerRow:0,bitsPerPixel:0)!
            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep:opaque)
            NSColor(calibratedWhite:0.96,alpha:1).setFill()
            let rect = NSRect(origin:.zero,size:opaque.size)
            rect.fill()
            NSGraphicsContext.current!.cgContext.draw(image.cgImage!,in:rect)
            NSGraphicsContext.restoreGraphicsState()
            try opaque.representation(using:.png,properties:[:])!.write(to:output.appendingPathComponent(name+".png"))
        }
        func button(_ title:String,_ row:Int?=nil)->NSButton {
            views.compactMap{$0 as? NSButton}.first{$0.title==title && (row==nil || $0.tag==row)}!
        }
        func choose(_ list:NSPopUpButton,_ index:Int) {
            list.selectItem(at:index)
            precondition(list.sendAction(list.action!,to:list.target))
        }
        func waitFor(_ text:String) {
            let limit=Date().addingTimeInterval(8)
            while Date()<limit {
                if views.compactMap({$0 as? NSTextField}).contains(where:{$0.stringValue.contains(text)}) {return}
                spin(0.05)
            }
            let labels = views.compactMap{$0 as? NSTextField}.map(\.stringValue)
            fatalError("Missing \(text), received \(labels)")
        }
        let lists = views.compactMap{$0 as? NSPopUpButton}
        let participants = lists.filter{$0.title=="Selecionar aparelho"}
        let mode = lists.first{$0.title=="Demonstração compartilhada"}!
        precondition(participants.count==4)
        let start = button("Abrir sala")
        precondition(!start.isEnabled)
        choose(participants[0],1)
        choose(participants[1],1)
        precondition(!start.isEnabled)
        waitFor("uma vaga")
        choose(participants[1],2)
        precondition(start.isEnabled)
        choose(mode,3)
        precondition(!start.isEnabled)
        choose(mode,1)
        waitFor("tela inteira")
        precondition(!button("Compartilhar áudio do sistema").isHidden)
        choose(mode,0)
        precondition(button("Compartilhar áudio do sistema").isHidden)
        try snapshot("config")
        start.performClick(nil)
        waitFor("Sala aberta")
        let clients = try ["viewer","alpha"].map { name -> Process in
            let p=Process()
            p.executableURL=executable
            p.arguments=["paired-verify",StreamAddress(loop)!.endpoint,name]
            p.standardOutput=FileHandle.nullDevice
            p.standardError=FileHandle.nullDevice
            try p.run()
            return p
        }
        defer { for client in clients where client.isRunning { client.terminate() } }
        waitFor("2 de 2")
        precondition(!participants[0].isEnabled && participants[0].isHidden)
        precondition(button("Fechar").isHidden)
        precondition(button("Dar controle",1).isHidden)
        button("Dar controle",0).performClick(nil)
        waitFor("Controlando")
        try snapshot("live")
        button("Retomar").performClick(nil)
        let deadline = Date().addingTimeInterval(4)
        while Date()<deadline && views.compactMap({$0 as? NSButton}).contains(where:{$0.title=="Retomar"}) { spin(0.05) }
        precondition(!button("Dar controle",0).isHidden)
        button("Retirar",1).performClick(nil)
        waitFor("Saiu")
        start.performClick(nil)
        precondition(start.title=="Abrir sala" && participants[0].isEnabled && !participants[0].isHidden)
        precondition(!button("Fechar").isHidden)
        spin(0.65)
        choose(mode,2)
        start.performClick(nil)
        waitFor("Sala aberta")
        start.performClick(nil)
        precondition(start.title=="Abrir sala")
        print("Room panel validated")
    }
}
