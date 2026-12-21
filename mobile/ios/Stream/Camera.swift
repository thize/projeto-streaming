import AVFoundation
import CoreImage
import ImageIO

final class Camera: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate {
    private let queue = DispatchQueue(label: "stream.mobile.preview")
    private let capture = AVCaptureSession()
    private let context = CIContext()
    private let colorSpace = CGColorSpaceCreateDeviceRGB()
    private static let jpegQualityKey = CIImageRepresentationOption(
        rawValue: kCGImageDestinationLossyCompressionQuality as String
    )
    private weak var worker: Worker?
    private let lock = NSLock()
    private var cancelled = false
    private var virtualGate = VirtualCameraGate(allowed: true)
    private var stopped: Bool { lock.withLock { cancelled } }
    private var last = -Double.infinity

    func start(_ source: Worker) {
        queue.async { [self] in
            guard !stopped, source.cameraAllowed else { return }
            worker = source
            guard AVCaptureDevice.authorizationStatus(for: .video) == .authorized,
                  let device = AVCaptureDevice.default(.builtInWideAngleCamera, for: .video, position: .front),
                  let input = try? AVCaptureDeviceInput(device: device), capture.canAddInput(input) else { fail(); return }
            capture.addInput(input)
            if capture.canSetSessionPreset(.vga640x480) { capture.sessionPreset = .vga640x480 }
            let output = AVCaptureVideoDataOutput()
            output.alwaysDiscardsLateVideoFrames = true
            output.setSampleBufferDelegate(self, queue: queue)
            guard capture.canAddOutput(output) else { fail(); return }
            capture.addOutput(output)
            guard !stopped, source.cameraAllowed else { return }
            capture.startRunning()
            if !capture.isRunning { fail() }
        }
    }
    private func fail() {
        DispatchQueue.main.async { [weak self] in
            guard let self, let worker, let model = worker.model, model.worker === worker, worker.camera === self else { return }
            worker.disableCamera()
            model.previewState = "Câmera indisponível"
        }
    }
    func stop() {
        lock.withLock {
            cancelled = true
            virtualGate.revoke()
        }
        queue.async { [self] in
            worker = nil
            if capture.isRunning { capture.stopRunning() }
        }
    }
    func captureOutput(_ output: AVCaptureOutput, didOutput sample: CMSampleBuffer, from connection: AVCaptureConnection) {
        let now = ProcessInfo.processInfo.systemUptime
        guard !stopped, let worker, worker.cameraAllowed, let buffer = sample.imageBuffer else { return }
        let sendPreview = now - last >= 0.33
        let sendVirtual = lock.withLock { !cancelled && virtualGate.shouldSend(at: now) }
        guard sendPreview || sendVirtual else { return }
        let image = CIImage(cvPixelBuffer: buffer)
        guard image.extent.width > 0, image.extent.height > 0 else { return }
        if sendPreview {
            last = now
            let scale = max(160/image.extent.width, 90/image.extent.height)
            let resized = image.transformed(by: CGAffineTransform(scaleX: scale, y: scale))
            let rect = CGRect(x: floor(resized.extent.midX-80), y: floor(resized.extent.midY-45), width: 160, height: 90)
            var pixels = [UInt8](repeating: 0, count: 57600)
            pixels.withUnsafeMutableBufferPointer { data in
                context.render(resized, toBitmap: data.baseAddress!, rowBytes: 640, bounds: rect, format: .BGRA8, colorSpace: colorSpace)
                _ = worker.sendPreview(data.baseAddress!, length: Int32(data.count))
            }
        }
        if sendVirtual, !stopped, worker.cameraAllowed, let jpeg = encodeVirtual(image) {
            _ = worker.sendVirtualCamera(jpeg)
        }
    }
    private func encodeVirtual(_ image: CIImage) -> Data? {
        let width = CGFloat(VirtualCameraFrame.width)
        let height = CGFloat(VirtualCameraFrame.height)
        let scale = max(width / image.extent.width, height / image.extent.height)
        let resized = image.transformed(by: CGAffineTransform(scaleX: scale, y: scale))
        let rect = CGRect(
            x: floor(resized.extent.midX - width / 2),
            y: floor(resized.extent.midY - height / 2),
            width: width,
            height: height
        )
        let cropped = resized.cropped(to: rect)
        return VirtualCameraFrame.selectQuality { quality in
            context.jpegRepresentation(
                of: cropped,
                colorSpace: colorSpace,
                options: [Self.jpegQualityKey: quality]
            )
        }
    }
}
