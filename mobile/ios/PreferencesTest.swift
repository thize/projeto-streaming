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
        print("OK offline preferences and display budget")
    }
}
