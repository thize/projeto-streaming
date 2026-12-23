import Foundation

@main struct PreferencesTest {
    static func main() {
        for audio in [true,false] {
            for direct in [true,false] {
                for order in ["0123456","6543210","4103256"] {
                    let model = Preferences(audio:audio,absolute:direct,order:order)
                    precondition(Preferences.parse(model.code) == model)
                }
            }
        }
        for bad in ["","STREAM1-01-0000000","STREAM1-02-0123456","STREAM1-10-012345X","STREAM1-11-0123456-access","STREAM2-11-0123456"] {
            precondition(Preferences.parse(bad) == nil)
        }
        for level in 0...3 {
            for economy in [true,false] {
                for low in [true,false] {
                    let rate = DisplayBudget.fps(economy:economy,lowPower:low,thermal:level)
                    if level == 3 { precondition(rate == 15) }
                    else if level == 2 || low || economy { precondition(rate == 30) }
                    else { precondition(rate == 60) }
                }
            }
        }
        precondition(DisplayBudget.fps(economy:false,lowPower:false,thermal:0,chosen:120) == 120)
        precondition(DisplayBudget.fps(economy:true,lowPower:false,thermal:0,chosen:120) == 30)
        func asked(_ picture: Picture, economy: Bool = false, screen: Int = 60) -> PictureRequest {
            picture.request(economy: economy, screenFPS: screen)
        }
        precondition(asked(Picture()) == PictureRequest(width:1920,height:1080,fps:60,kbps:0))
        precondition(asked(Picture(resolution:"computer",fps:30,mbps:40)) == PictureRequest(width:0,height:0,fps:30,kbps:40000))
        precondition(asked(Picture(resolution:"hd",fps:120,mbps:5), screen:120) == PictureRequest(width:1280,height:720,fps:120,kbps:5000))
        precondition(asked(Picture(fps:120)).fps == 60)
        precondition(asked(Picture(fps:120), economy:true, screen:120).fps == 30)
        precondition(asked(Picture(resolution:"?",fps:7,mbps:-1)) == asked(Picture()))
        let name = "local.stream.test.picture"
        let defaults = UserDefaults(suiteName:name)!
        defaults.removePersistentDomain(forName:name)
        precondition(Picture.stored(defaults) == Picture())
        defaults.set("hd", forKey:"videoResolution")
        defaults.set(30, forKey:"videoFps")
        defaults.set(20, forKey:"videoMbps")
        precondition(Picture.stored(defaults) == Picture(resolution:"hd",fps:30,mbps:20))
        defaults.removePersistentDomain(forName:name)
        print("OK offline preferences, picture and display budget")
    }
}
