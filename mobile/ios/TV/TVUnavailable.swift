import Foundation

// Apple TV has no camera, microphone or battery of its own. The shared session code
// still names these types, and the TV interface never asks for any of them.
final class Camera {
    func start(_ worker: Worker) {}
    func stop() {}
}

final class Microphone {
    func start(_ worker: Worker) throws { throw CocoaError(.featureUnsupported) }
    func stop() {}
}

final class EnergyRecording {
    var armed = false
    func start(_ player: Player) {}
    func interrupted() {}
    func finish() {}
}
