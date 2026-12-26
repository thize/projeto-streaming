import AVFoundation

// The only place that picks the category. The default one goes mute with the silent switch.
enum AudioSession {
    static func configure(microphone: Bool) throws {
        let session = AVAudioSession.sharedInstance()
        #if !os(tvOS)
        // Apple TV has no microphone of its own and no speaker to fall back to.
        if microphone {
            try session.setCategory(.playAndRecord, mode: .voiceChat, options: [.defaultToSpeaker])
            return
        }
        #endif
        try session.setCategory(.playback, mode: .default, options: [.mixWithOthers])
    }
}
