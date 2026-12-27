import AppKit

private let iconSizes = [16, 32, 128, 256, 512]

private func drawIcon(pixels: Int) -> Data? {
  guard
    let bitmap = NSBitmapImageRep(
      bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
      isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)
  else { return nil }
  NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
  let unit = CGFloat(pixels) / 100
  func fill(_ x: CGFloat, _ y: CGFloat, _ width: CGFloat, _ height: CGFloat, corner: CGFloat, _ color: NSColor) {
    color.setFill()
    let place = NSRect(x: x * unit, y: y * unit, width: width * unit, height: height * unit)
    NSBezierPath(roundedRect: place, xRadius: corner * unit, yRadius: corner * unit).fill()
  }
  let ink = NSColor(srgbRed: 0.082, green: 0.082, blue: 0.082, alpha: 1)
  let orange = NSColor(srgbRed: 0.933, green: 0.353, blue: 0, alpha: 1)
  fill(10, 10, 80, 80, corner: 18, ink)
  for (x, bottom, color) in [(26, 28, .white), (43, 46, orange), (60, 36, .white)] as [(CGFloat, CGFloat, NSColor)] {
    fill(x, bottom, 14, 72 - bottom, corner: 4, color)
  }
  return bitmap.representation(using: .png, properties: [:])
}

func writeIcons(to folder: URL) {
  for size in iconSizes {
    try? drawIcon(pixels: size)?.write(to: folder.appendingPathComponent("icon_\(size)x\(size).png"))
    try? drawIcon(pixels: size * 2)?.write(to: folder.appendingPathComponent("icon_\(size)x\(size)@2x.png"))
  }
}
