#!/usr/bin/env swift
// Generates AppIcon.icns for Wallpaper Studio.
// Usage: swift scripts/make-icon.swift [output.icns]
import Foundation
import CoreGraphics
import ImageIO
import UniformTypeIdentifiers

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
    ctx.addPath(tilePath)
    ctx.clip()

    // Base night gradient.
    let base = CGGradient(
        colorsSpace: cs,
        colors: [
            CGColor(red: 0.04, green: 0.06, blue: 0.15, alpha: 1),
            CGColor(red: 0.09, green: 0.08, blue: 0.27, alpha: 1),
            CGColor(red: 0.03, green: 0.11, blue: 0.23, alpha: 1),
        ] as CFArray,
        locations: [0.0, 0.55, 1.0]
    )!
    ctx.drawLinearGradient(
        base,
        start: CGPoint(x: 512, y: 0), end: CGPoint(x: 512, y: 1024),
        options: []
    )

    // Aurora glows.
    func glow(_ x: CGFloat, _ y: CGFloat, _ r: CGFloat, _ color: (CGFloat, CGFloat, CGFloat), _ alpha: CGFloat) {
        let grad = CGGradient(
            colorsSpace: cs,
            colors: [
                CGColor(red: color.0, green: color.1, blue: color.2, alpha: alpha),
                CGColor(red: color.0, green: color.1, blue: color.2, alpha: 0),
            ] as CFArray,
            locations: [0.0, 1.0]
        )!
        ctx.drawRadialGradient(
            grad,
            startCenter: CGPoint(x: x, y: y), startRadius: 0,
            endCenter: CGPoint(x: x, y: y), endRadius: r,
            options: []
        )
    }
    glow(230, 800, 560, (0.55, 0.26, 0.96), 0.90)
    glow(820, 640, 500, (0.05, 0.80, 0.90), 0.72)
    glow(500, 140, 480, (1.00, 0.24, 0.55), 0.62)
    glow(760, 280, 360, (1.00, 0.55, 0.20), 0.35)

    // Picture frame.
    let frame = CGRect(x: 262, y: 312, width: 500, height: 400)
    let framePath = CGPath(roundedRect: frame, cornerWidth: 42, cornerHeight: 42, transform: nil)
    ctx.addPath(framePath)
    ctx.setStrokeColor(CGColor(red: 1, green: 1, blue: 1, alpha: 0.94))
    ctx.setLineWidth(30)
    ctx.setLineJoin(.round)
    ctx.strokePath()

    // Scene inside the frame.
    ctx.saveGState()
    let inner = CGRect(x: 277, y: 327, width: 470, height: 370)
    ctx.addPath(CGPath(roundedRect: inner, cornerWidth: 27, cornerHeight: 27, transform: nil))
    ctx.clip()

    // Sun.
    ctx.setFillColor(CGColor(red: 1, green: 1, blue: 1, alpha: 0.95))
    ctx.fillEllipse(in: CGRect(x: 606, y: 550, width: 92, height: 92))

    // Mountains.
    let mountains = CGMutablePath()
    mountains.move(to: CGPoint(x: 250, y: 300))
    mountains.addLine(to: CGPoint(x: 420, y: 505))
    mountains.addLine(to: CGPoint(x: 530, y: 410))
    mountains.addLine(to: CGPoint(x: 660, y: 540))
    mountains.addLine(to: CGPoint(x: 780, y: 390))
    mountains.addLine(to: CGPoint(x: 780, y: 300))
    mountains.closeSubpath()
    ctx.addPath(mountains)
    ctx.setFillColor(CGColor(red: 1, green: 1, blue: 1, alpha: 0.90))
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
