import Cocoa
import CoreGraphics

struct ResolutionOption: Equatable {
    let key: String
    let title: String
    let width: Int
    let height: Int
    let aspectRatio: String
    let isClientNative: Bool
    let isCustom: Bool
}

enum ResolutionCatalog {
    static let standardPresets: [(key: String, label: String, w: Int, h: Int)] = [
        ("host_native", "Nativa do Host", 0, 0),
        ("720p", "720p", 1280, 720),
        ("1080p", "1080p", 1920, 1080),
        ("1440p", "1440p", 2560, 1440),
        ("2560x1080", "Ultrawide", 2560, 1080),
        ("3440x1440", "Ultrawide QHD", 3440, 1440),
        ("4k", "4K UHD", 3840, 2160)
    ]

    static func aspectRatioString(width: Int, height: Int) -> String {
        guard width > 0, height > 0 else { return "" }
        let ratio = Double(width) / Double(height)
        if ratio >= 2.30 && ratio <= 2.45 {
            return "21:9"
        }
        let known: [(Double, String)] = [
            (16.0 / 9.0, "16:9"),
            (16.0 / 10.0, "16:10"),
            (32.0 / 9.0, "32:9"),
            (3.0 / 2.0, "3:2"),
            (4.0 / 3.0, "4:3"),
            (5.0 / 4.0, "5:4")
        ]
        for (target, label) in known {
            if abs(ratio - target) / target <= 0.015 {
                return label
            }
        }
        var a = width
        var b = height
        while b != 0 {
            let t = a % b
            a = b
            b = t
        }
        let g = max(1, a)
        let rw = width / g
        let rh = height / g
        if rw > 50 || rh > 50 {
            return String(format: "%.2f:1", ratio)
        }
        return "\(rw):\(rh)"
    }

    static func scaledDimensions(width: Int, height: Int, scalePercent: Int) -> (w: Int, h: Int) {
        guard width > 0, height > 0 else { return (0, 0) }
        let clampedScale = max(50, min(200, scalePercent))
        let factor = Double(clampedScale) / 100.0
        let w = max(640, min(7680, Int((Double(width) * factor).rounded()))) & ~1
        let h = max(360, min(4320, Int((Double(height) * factor).rounded()))) & ~1
        return (w, h)
    }

    /// Smooth piecewise-linear pixel-area + sublinear-FPS formula matching Artemis.
    static func recommendedBitrateKbps(width: Int, height: Int, fps: Int, yuv444: Bool = false) -> Int {
        let w = (width > 0 && height > 0) ? Double(width) : 1920.0
        let h = (width > 0 && height > 0) ? Double(height) : 1080.0
        let pixels = w * h
        let table: [(Double, Double)] = [
            (640.0 * 360.0, 1.0),
            (854.0 * 480.0, 2.0),
            (1280.0 * 720.0, 5.0),
            (1920.0 * 1080.0, 10.0),
            (2560.0 * 1440.0, 20.0),
            (3840.0 * 2160.0, 40.0)
        ]
        let resFactor: Double
        if pixels <= table[0].0 {
            resFactor = table[0].1
        } else if pixels >= table[table.count - 1].0 {
            resFactor = table[table.count - 1].1
        } else {
            var found = table[0].1
            for i in 0..<(table.count - 1) {
                let (p0, f0) = table[i]
                let (p1, f1) = table[i + 1]
                if pixels >= p0 && pixels <= p1 {
                    let t = (pixels - p0) / (p1 - p0)
                    found = f0 + t * (f1 - f0)
                    break
                }
            }
            resFactor = found
        }
        let fpsEff = Double(max(10, min(500, fps > 0 ? fps : 60)))
        let fpsFactor = (fpsEff <= 60.0 ? fpsEff : sqrt(fpsEff / 60.0) * 60.0) / 30.0
        let baseMbps = max(1.0, (resFactor * fpsFactor).rounded())
        let baseKbps = max(1_500, min(150_000, Int(baseMbps) * 1_000))
        if yuv444 {
            return min(500_000, (baseKbps * 150) / 100)
        }
        return baseKbps
    }

    static func detectClientDisplays() -> (native: (w: Int, h: Int, hz: Int)?, safeArea: (w: Int, h: Int)?) {
        let displayID = CGMainDisplayID()
        let currentMode = CGDisplayCopyDisplayMode(displayID)
        var nativeW = currentMode?.pixelWidth ?? 0
        var nativeH = currentMode?.pixelHeight ?? 0
        let modeHz = currentMode.map { Int($0.refreshRate.rounded()) } ?? 0
        let screenHz = NSScreen.main?.maximumFramesPerSecond ?? 0
        let hz = max(screenHz, modeHz)

        // Inspect all display modes to find the true unscaled panel resolution (kDisplayModeNativeFlag = 0x02000000).
        let nativeFlag: UInt32 = 0x02000000
        let opts = [kCGDisplayShowDuplicateLowResolutionModes: kCFBooleanFalse] as CFDictionary
        if let modes = CGDisplayCopyAllDisplayModes(displayID, opts) as? [CGDisplayMode] {
            var bestPixels = 0
            for m in modes where (m.ioFlags & nativeFlag) != 0 {
                let px = m.pixelWidth * m.pixelHeight
                if m.pixelWidth <= 8192 && m.pixelHeight <= 4320 && px > bestPixels {
                    bestPixels = px
                    nativeW = m.pixelWidth
                    nativeH = m.pixelHeight
                }
            }
        }
        guard nativeW >= 640 && nativeH >= 360 else {
            return (nil, nil)
        }
        let evenW = min(7680, nativeW) & ~1
        let evenH = min(4320, nativeH) & ~1

        var safeArea: (w: Int, h: Int)?
        if CGDisplayIsBuiltin(displayID) != 0,
           let screen = NSScreen.main,
           screen.safeAreaInsets.top > 0,
           screen.frame.height > 0 {
            let scale = Double(evenH) / Double(screen.frame.height)
            let notchPx = Int((Double(screen.safeAreaInsets.top) * scale).rounded())
            let safeH = max(360, evenH - notchPx) & ~1
            if safeH < evenH && safeH >= 360 {
                safeArea = (evenW, safeH)
            }
        }
        return ((evenW, evenH, hz > 0 ? hz : 60), safeArea)
    }

    static func buildPresets(
        clientNative: (w: Int, h: Int, hz: Int)? = nil,
        clientSafeArea: (w: Int, h: Int)? = nil,
        customWidth: Int = 1920,
        customHeight: Int = 1080
    ) -> [ResolutionOption] {
        var options: [ResolutionOption] = []
        if let n = clientNative, n.w >= 640, n.h >= 360 {
            let ar = aspectRatioString(width: n.w, height: n.h)
            options.append(ResolutionOption(
                key: "client_native",
                title: "Tela do Cliente · \(n.w)×\(n.h) (\(ar))",
                width: n.w,
                height: n.h,
                aspectRatio: ar,
                isClientNative: true,
                isCustom: false
            ))
        }
        if let s = clientSafeArea, s.w >= 640, s.h >= 360 {
            let ar = aspectRatioString(width: s.w, height: s.h)
            options.append(ResolutionOption(
                key: "client_safe",
                title: "Cliente sem notch · \(s.w)×\(s.h) (\(ar))",
                width: s.w,
                height: s.h,
                aspectRatio: ar,
                isClientNative: true,
                isCustom: false
            ))
        }
        for preset in standardPresets {
            if preset.w == 0 {
                options.append(ResolutionOption(
                    key: preset.key,
                    title: preset.label,
                    width: 0,
                    height: 0,
                    aspectRatio: "",
                    isClientNative: false,
                    isCustom: false
                ))
            } else {
                let ar = aspectRatioString(width: preset.w, height: preset.h)
                options.append(ResolutionOption(
                    key: preset.key,
                    title: "\(preset.label) · \(preset.w)×\(preset.h) (\(ar))",
                    width: preset.w,
                    height: preset.h,
                    aspectRatio: ar,
                    isClientNative: false,
                    isCustom: false
                ))
            }
        }
        let cw = max(640, min(7680, customWidth)) & ~1
        let ch = max(360, min(4320, customHeight)) & ~1
        let car = aspectRatioString(width: cw, height: ch)
        options.append(ResolutionOption(
            key: "custom",
            title: "Personalizada · \(cw)×\(ch) (\(car))",
            width: cw,
            height: ch,
            aspectRatio: car,
            isClientNative: false,
            isCustom: true
        ))
        return options
    }

    static func fpsOptions(clientNativeHz: Int?) -> [(title: String, value: Int)] {
        var values = [30, 60, 90, 120, 144, 165, 240, 360]
        if let hz = clientNativeHz, (10...500).contains(hz), !values.contains(hz) {
            values.append(hz)
            values.sort()
        }
        var items = values.map { val -> (title: String, value: Int) in
            if let hz = clientNativeHz, val == hz {
                return ("\(val) fps · nativo", val)
            }
            return ("\(val) fps", val)
        }
        items.append(("Personalizado…", -1))
        return items
    }

    static func clampCustomResolution(width: Int, height: Int) -> (w: Int, h: Int)? {
        guard (640...7680).contains(width), (360...4320).contains(height) else {
            return nil
        }
        return (width & ~1, height & ~1)
    }
}
