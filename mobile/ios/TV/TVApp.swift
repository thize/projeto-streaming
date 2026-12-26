import AVFoundation
import SwiftUI

@main
struct StreamTVApp: App {
    @StateObject private var model = Model()
    @Environment(\.scenePhase) private var phase
    @State private var started = false

    var body: some Scene {
        WindowGroup {
            root
                .onAppear {
                    guard !started else { return }
                    started = true
                    // Muting on the TV is applied to the player, so the sound is always requested.
                    model.audio = true
                    model.refresh()
                }
                .onReceive(NotificationCenter.default.publisher(for: AVAudioSession.interruptionNotification)
                    .receive(on: RunLoop.main)) { model.interrupt($0) }
                .onReceive(NotificationCenter.default.publisher(for: AVAudioSession.routeChangeNotification)
                    .receive(on: RunLoop.main)) { model.routeChanged($0) }
                .onChange(of: phase) { _, value in
                    if value == .inactive { model.suspendInput() }
                    if value == .background { model.background() }
                    if value == .active && model.worker == nil { model.refresh() }
                }
        }
    }

    // Swapped in place rather than presented, so that Menu has no presentation to dismiss.
    @ViewBuilder
    private var root: some View {
        if model.worker != nil && !model.scanning {
            TVSession(model: model)
        } else {
            TVHome(model: model)
        }
    }
}
