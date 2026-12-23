import UIKit

// The screen stays on while any reason holds, so one owner releasing does not cancel another.
@MainActor
enum ScreenAwake {
    enum Reason { case session, energyReport }
    private static var reasons: Set<Reason> = []

    static func set(_ reason: Reason, _ awake: Bool) {
        if awake { reasons.insert(reason) } else { reasons.remove(reason) }
        UIApplication.shared.isIdleTimerDisabled = !reasons.isEmpty
    }
}
