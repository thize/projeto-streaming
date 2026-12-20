#if DEBUG && targetEnvironment(simulator)
import AVFoundation

extension Model {
    // Simulate events at the app boundary. No actual call or device is required.
    func runInterruptionProbe(_ source: Worker) {
        let begin = Notification(name: AVAudioSession.interruptionNotification,
            userInfo: [AVAudioSessionInterruptionTypeKey: AVAudioSession.InterruptionType.began.rawValue])
        let end = Notification(name: AVAudioSession.interruptionNotification, userInfo: [
            AVAudioSessionInterruptionTypeKey: AVAudioSession.InterruptionType.ended.rawValue,
            AVAudioSessionInterruptionOptionKey: AVAudioSession.InterruptionOptions.shouldResume.rawValue])
        let unplug = Notification(name: AVAudioSession.routeChangeNotification, userInfo: [
            AVAudioSessionRouteChangeReasonKey: AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue])
        DispatchQueue.main.asyncAfter(deadline: .now() + 2) { [weak self, weak source] in
            guard let self, let source, worker === source else { return }
            interrupt(begin)
            guard audioPaused, source.microphoneRevoked, !source.cameraRevoked else { return }
            resumeSound()
            guard audioPaused else { return }
            interrupt(end)
            guard !audioPaused else { return }
            if ProcessInfo.processInfo.environment["STREAM_TEST_PAUSE"] == "1" {
                pauseSession()
                interrupt(begin)
                interrupt(end)
                resumeSound()
                guard isPaused, audioPaused, source.mic == nil, source.camera == nil,
                      source.microphoneRevoked, source.cameraRevoked else { return }
                // Simulate queued approvals arriving after the user paused.
                event(source, 11, "on")
                event(source, 17, "on")
                guard micState.isEmpty, previewState.isEmpty else { return }
                resumeSession()
                guard !isPaused, !audioPaused else { return }
                pauseSession()
                routeChanged(unplug)
                resumeSession()
                guard !isPaused, audioPaused else { return }
                resumeSound()
                guard !audioPaused else { return }
            }
            interrupt(begin)
            routeChanged(unplug)
            interrupt(end)
            guard audioPaused, source.mic == nil else { return }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) { [weak self, weak source] in
                guard let self, let source, worker === source else { return }
                resumeSound()
                guard !audioPaused else { return }
                let file = URL.cachesDirectory.appending(path: "stream-test-resume")
                try? "ok".write(to: file, atomically: true, encoding: .utf8)
            }
        }
    }
}
#endif
