import AVFoundation
import CoreImage

final class Camera: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate {
    private let queue = DispatchQueue(label: "stream.mobile.preview")
    private let capture = AVCaptureSession()
    private let context = CIContext()
    private weak var worker: Worker?
    private let lock = NSLock()
    private var cancelled = false
    private var stopped: Bool { lock.withLock { cancelled } }
    private var last = -Double.infinity

    func start(_ source: Worker) {
        queue.async { [self] in
            guard !stopped else { return }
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
            guard !stopped else { return }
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
        lock.withLock { cancelled = true }
        queue.async { [self] in
            worker = nil
            if capture.isRunning { capture.stopRunning() }
        }
    }
    func captureOutput(_ output: AVCaptureOutput, didOutput sample: CMSampleBuffer, from connection: AVCaptureConnection) {
        let now = ProcessInfo.processInfo.systemUptime
        guard !stopped, let worker, now - last >= 0.33, let buffer = sample.imageBuffer else { return }
        last = now
        let image = CIImage(cvPixelBuffer: buffer)
        let scale = max(160/image.extent.width, 90/image.extent.height)
        let resized = image.transformed(by: CGAffineTransform(scaleX: scale, y: scale))
        let rect = CGRect(x: floor(resized.extent.midX-80), y: floor(resized.extent.midY-45), width: 160, height: 90)
        var pixels = [UInt8](repeating: 0, count: 57600)
        pixels.withUnsafeMutableBufferPointer { data in
            context.render(resized, toBitmap: data.baseAddress!, rowBytes: 640, bounds: rect, format: .BGRA8, colorSpace: CGColorSpaceCreateDeviceRGB())
            _ = stream_preview(worker.ptr, data.baseAddress, Int32(data.count))
        }
    }
}
