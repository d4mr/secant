// Whether the hole on the demo's `moving` screen and the red view behind it
// ever part, in a recording of the display: a screenshot is put together at a
// moment of its own and cannot say. The recording of a test is kept with
//
//     SECANT_KEEP_RECORDINGS=1 ios/test.sh --release testAMovingHoleAndItsViewStayTogether
//     xcrun swiftc -O ios/examples/demo/tests/hole.swift -o target/hole
//     target/hole out/ios-tests/*.mp4

import AVFoundation

typealias Box = (left: Int, top: Int, right: Int, bottom: Int)

for path in CommandLine.arguments.dropFirst() {
    let asset = AVURLAsset(url: URL(fileURLWithPath: path))
    guard let track = asset.tracks(withMediaType: .video).first, let reader = try? AVAssetReader(asset: asset) else { continue }
    let output = AVAssetReaderTrackOutput(track: track, outputSettings: [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA])
    reader.add(output)
    reader.startReading()
    var seen = 0, moved = 0, last: Box?, apart: [Int] = []
    while let sample = output.copyNextSampleBuffer(), let image = CMSampleBufferGetImageBuffer(sample) {
        CVPixelBufferLockBaseAddress(image, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(image, .readOnly) }
        let (width, height, row) = (CVPixelBufferGetWidth(image), CVPixelBufferGetHeight(image), CVPixelBufferGetBytesPerRow(image))
        let bytes = CVPixelBufferGetBaseAddress(image)!.assumingMemoryBound(to: UInt8.self)
        // Blue, green, red. Not yet fully red while the app fades in.
        let color = { (x: Int, y: Int) in (0..<3).map { bytes[y * row + x * 4 + $0] } }
        let red = { (x: Int, y: Int) in let c = color(x, y); return c[2] > 200 && c[1] < 60 && c[0] < 60 }
        let hole = { (x: Int, y: Int) in color(x, y).min()! < 200 }
        let points = stride(from: 0, to: height, by: 24).lazy.flatMap { y in stride(from: 0, to: width, by: 24).lazy.map { x in (x, y) } }
        guard let at = points.first(where: { red($0.0, $0.1) }) else { continue }
        let grow = { (inside: (Int, Int) -> Bool) -> Box in
            var box: Box = (at.0, at.1, at.0, at.1)
            while box.left > 0 && inside(box.left - 1, at.1) { box.left -= 1 }
            while box.right < width - 1 && inside(box.right + 1, at.1) { box.right += 1 }
            while box.top > 0 && inside(at.0, box.top - 1) { box.top -= 1 }
            while box.bottom < height - 1 && inside(at.0, box.bottom + 1) { box.bottom += 1 }
            return box
        }
        let (view, around) = (grow(red), grow(hole))
        // Something red on the Home Screen is not in a square hole.
        let (wide, high) = (around.right - around.left, around.bottom - around.top)
        guard abs(wide - high) < 8, wide > 200 else { continue }
        seen += 1
        if let last, last != around { moved += 1 }
        last = around
        // The codec blurs an edge by a few pixels.
        let gap = max(view.left - around.left, view.top - around.top, around.right - view.right, around.bottom - view.bottom)
        if gap > 6 { apart.append(gap) }
    }
    print("\(path): \(apart.count) of \(seen) frames apart, \(moved) moved, gaps in pixels \(apart.prefix(20))")
}
