import AppKit
import Vision

// Generate a synthetic text strip, or read the same strip back after encoding.
let rows = ["Stream desktop 4827", "Monitor online 5936", "Audio stereo 1648", "Video capture 7253"]
let path = URL(fileURLWithPath: CommandLine.arguments[2])
if CommandLine.arguments[1] == "draw" {
    let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 1280, pixelsHigh: 160,
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
    NSColor(calibratedWhite: 0.09, alpha: 1).setFill()
    NSRect(x: 0, y: 0, width: 1280, height: 160).fill()
    for (i, row) in rows.enumerated() {
        (row as NSString).draw(at: CGPoint(x: 24, y: 124-40*i), withAttributes: [
            .font: NSFont.monospacedSystemFont(ofSize: CGFloat(12+i*4), weight: .regular),
            .foregroundColor: NSColor.white])
    }
    for (i, color) in [NSColor.red, .green, .blue, .cyan, .magenta, .yellow, .white, .gray].enumerated() {
        color.setFill()
        NSRect(x: 448+i*104, y: 0, width: 104, height: 160).fill()
    }
    NSGraphicsContext.restoreGraphicsState()
    try bitmap.representation(using: .png, properties: [:])!.write(to: path)
} else {
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.usesLanguageCorrection = false
    request.recognitionLanguages = ["en-US"]
    try VNImageRequestHandler(url: path).perform([request])
    let words = (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }.joined(separator: " ")
    print(rows.filter { words.contains($0) }.count)
}
