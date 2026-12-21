import CoreImage
import Foundation
import ImageIO

@main enum VirtualCameraFrameTest {
    private static func fakeJPEG(_ size: Int, soi: Bool = true) -> Data {
        var data = Data(count: size)
        if soi && size >= 2 {
            data[0] = 0xFF
            data[1] = 0xD8
        }
        return data
    }

    static func main() {
        // 1. JPEG size bounds (4..=65535) and SOI header (FF D8).
        precondition(!VirtualCameraFrame.isValidJPEG(Data()))
        precondition(!VirtualCameraFrame.isValidJPEG(fakeJPEG(3)))
        precondition(!VirtualCameraFrame.isValidJPEG(fakeJPEG(4, soi: false)))
        precondition(VirtualCameraFrame.isValidJPEG(fakeJPEG(4)))
        precondition(VirtualCameraFrame.isValidJPEG(fakeJPEG(65535)))
        precondition(!VirtualCameraFrame.isValidJPEG(fakeJPEG(65536)))

        // 2. Quality down-stepping stops at the first valid JPEG within 65535 bytes.
        var tried: [Double] = []
        let stepped = VirtualCameraFrame.selectQuality { q in
            tried.append(q)
            if q > 0.5 { return fakeJPEG(70000) }
            if q > 0.3 { return fakeJPEG(65536) }
            return fakeJPEG(12345)
        }
        precondition(tried == VirtualCameraFrame.qualities)
        precondition(stepped?.count == 12345)

        tried.removeAll()
        let first = VirtualCameraFrame.selectQuality { q in
            tried.append(q)
            return fakeJPEG(4000)
        }
        precondition(tried == [0.72] && first?.count == 4000)
        precondition(VirtualCameraFrame.selectQuality { _ in fakeJPEG(70000) } == nil)
        precondition(VirtualCameraFrame.selectQuality { _ in fakeJPEG(500, soi: false) } == nil)

        // 3. Consent, revocation, and monotonic rate gating.
        var denied = VirtualCameraGate(allowed: false)
        precondition(!denied.allowed && !denied.shouldSend(at: 0))

        var gate = VirtualCameraGate(allowed: true, minInterval: 0.1)
        precondition(gate.shouldSend(at: 0.0))
        precondition(!gate.shouldSend(at: 0.05))
        precondition(!gate.shouldSend(at: 0.099))
        precondition(gate.shouldSend(at: 0.10))
        precondition(!gate.shouldSend(at: 0.09))
        precondition(!gate.shouldSend(at: .nan))
        precondition(gate.shouldSend(at: 0.25))

        gate.revoke()
        precondition(!gate.allowed)
        precondition(!gate.shouldSend(at: 10.0))

        // 4. Real CoreImage 640x360 crop & JPEG representation matches protocol constraints.
        let context = CIContext()
        let colorSpace = CGColorSpaceCreateDeviceRGB()
        let source = CIImage(color: CIColor(red: 0.2, green: 0.6, blue: 0.9))
            .cropped(to: CGRect(x: 0, y: 0, width: 640, height: 480))
        let w = CGFloat(VirtualCameraFrame.width)
        let h = CGFloat(VirtualCameraFrame.height)
        let scale = max(w / source.extent.width, h / source.extent.height)
        let resized = source.transformed(by: CGAffineTransform(scaleX: scale, y: scale))
        let rect = CGRect(x: floor(resized.extent.midX - w / 2), y: floor(resized.extent.midY - h / 2), width: w, height: h)
        let cropped = resized.cropped(to: rect)
        let qualityKey = CIImageRepresentationOption(rawValue: kCGImageDestinationLossyCompressionQuality as String)
        let encoded = VirtualCameraFrame.selectQuality { q in
            context.jpegRepresentation(of: cropped, colorSpace: colorSpace, options: [qualityKey: q])
        }
        precondition(encoded != nil && VirtualCameraFrame.isValidJPEG(encoded!))
        let decoded = CIImage(data: encoded!)
        precondition(decoded?.extent.width == 640 && decoded?.extent.height == 360)

        print("OK virtual camera 640x360 JPEG bounds, quality step-down, consent/revocation gate and CoreImage encode")
    }
}
