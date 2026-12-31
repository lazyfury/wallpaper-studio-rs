#!/usr/bin/env swift
// Generates AppIcon.icns for Wallpaper Studio.
// Usage: swift scripts/make-icon.swift [output.icns]
//
// Flat, minimal landscape mark: warm paper tile, coral sun and three solid
// layered hills (no neon/aurora gradient).
import Foundation
import CoreGraphics
import ImageIO
import UniformTypeIdentifiers

func color(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat, _ a: CGFloat = 1) -> CGColor {
    CGColor(red: r, green: g, blue: b, alpha: a)
}

func makeMaster() -> CGImage {
    let size = 1024
    let cs = CGColorSpaceCreateDeviceRGB()
    let ctx = CGContext(
        data: nil, width: size, height: size,
        bitsPerComponent: 8, bytesPerRow: 0, space: cs,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    )!

    // macOS-style rounded square with padding.
    let tile = CGRect(x: 100, y: 100, width: 824, height: 824)
    let tilePath = CGPath(roundedRect: tile, cornerWidth: 185, cornerHeight: 185, transform: nil)
    ctx.saveGState()
    ctx.addPath(tilePath)
    ctx.clip()

    // Warm paper base (flat solid colour).
    ctx.setFillColor(color(0.957, 0.937, 0.898))
    ctx.fill(tile)

    // Sun.
    ctx.setFillColor(color(0.941, 0.412, 0.227))
    ctx.fillEllipse(in: CGRect(x: 532, y: 512, width: 256, height: 256))

    // Back hill (sage).
    let back = CGMutablePath()
    back.move(to: CGPoint(x: 100, y: 438))
    back.addCurve(
        to: CGPoint(x: 540, y: 468),
        control1: CGPoint(x: 255, y: 378),
        control2: CGPoint(x: 400, y: 520)
    )
    back.addCurve(
        to: CGPoint(x: 924, y: 430),
        control1: CGPoint(x: 690, y: 425),
        control2: CGPoint(x: 820, y: 372)
    )
    back.addLine(to: CGPoint(x: 924, y: 100))
    back.addLine(to: CGPoint(x: 100, y: 100))
    back.closeSubpath()
    ctx.addPath(back)
    ctx.setFillColor(color(0.663, 0.769, 0.714))
    ctx.fillPath()

    // Middle hill (muted teal).
    let middle = CGMutablePath()
    middle.move(to: CGPoint(x: 100, y: 345))
    middle.addCurve(
        to: CGPoint(x: 555, y: 378),
        control1: CGPoint(x: 240, y: 318),
        control2: CGPoint(x: 395, y: 425)
    )
    middle.addCurve(
        to: CGPoint(x: 924, y: 320),
        control1: CGPoint(x: 690, y: 340),
        control2: CGPoint(x: 805, y: 265)
    )
    middle.addLine(to: CGPoint(x: 924, y: 100))
    middle.addLine(to: CGPoint(x: 100, y: 100))
    middle.closeSubpath()
    ctx.addPath(middle)
    ctx.setFillColor(color(0.369, 0.580, 0.537))
    ctx.fillPath()

    // Foreground hill (deep pine).
    let front = CGMutablePath()
    front.move(to: CGPoint(x: 100, y: 238))
    front.addCurve(
        to: CGPoint(x: 520, y: 286),
        control1: CGPoint(x: 235, y: 214),
        control2: CGPoint(x: 370, y: 328)
    )
    front.addCurve(
        to: CGPoint(x: 924, y: 222),
        control1: CGPoint(x: 675, y: 250),
        control2: CGPoint(x: 800, y: 180)
    )
    front.addLine(to: CGPoint(x: 924, y: 100))
    front.addLine(to: CGPoint(x: 100, y: 100))
    front.closeSubpath()
    ctx.addPath(front)
    ctx.setFillColor(color(0.118, 0.231, 0.227))
    ctx.fillPath()

    ctx.restoreGState()
    return ctx.makeImage()!
}

func writePNG(_ image: CGImage, size: Int, to url: URL) {
    let cs = CGColorSpaceCreateDeviceRGB()
    let ctx = CGContext(
        data: nil, width: size, height: size,
        bitsPerComponent: 8, bytesPerRow: 0, space: cs,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    )!
    ctx.interpolationQuality = .high
    ctx.draw(image, in: CGRect(x: 0, y: 0, width: size, height: size))
    let out = ctx.makeImage()!
    let dest = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil)!
    CGImageDestinationAddImage(dest, out, nil)
    guard CGImageDestinationFinalize(dest) else {
        fatalError("failed to write \(url.path)")
    }
}

let args = CommandLine.arguments
let outURL = URL(fileURLWithPath: args.count > 1 ? args[1] : "packaging/AppIcon.icns")
let iconset = FileManager.default.temporaryDirectory.appendingPathComponent("AppIcon-\(UUID().uuidString).iconset")
try FileManager.default.createDirectory(at: iconset, withIntermediateDirectories: true)

let master = makeMaster()
let entries: [(String, Int)] = [
    ("icon_16x16.png", 16),
    ("icon_16x16@2x.png", 32),
    ("icon_32x32.png", 32),
    ("icon_32x32@2x.png", 64),
    ("icon_128x128.png", 128),
    ("icon_128x128@2x.png", 256),
    ("icon_256x256.png", 256),
    ("icon_256x256@2x.png", 512),
    ("icon_512x512.png", 512),
    ("icon_512x512@2x.png", 1024),
]
for (name, px) in entries {
    writePNG(master, size: px, to: iconset.appendingPathComponent(name))
}

let iconutil = Process()
iconutil.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
iconutil.arguments = ["-c", "icns", iconset.path, "-o", outURL.path]
try iconutil.run()
iconutil.waitUntilExit()
try? FileManager.default.removeItem(at: iconset)
guard iconutil.terminationStatus == 0 else { fatalError("iconutil failed") }
print("wrote \(outURL.path)")
