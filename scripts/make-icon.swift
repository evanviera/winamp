import AppKit

let image = NSImage(size: NSSize(width: 1024, height: 1024), flipped: false) { _ in
    func fill(_ rgb: UInt32, _ rect: NSRect, radius: CGFloat = 0) {
        NSColor(srgbRed: CGFloat((rgb >> 16) & 255) / 255,
                green: CGFloat((rgb >> 8) & 255) / 255,
                blue: CGFloat(rgb & 255) / 255, alpha: 1).setFill()
        NSBezierPath(roundedRect: rect, xRadius: radius, yRadius: radius).fill()
    }
    fill(0x11151c, NSRect(x: 96, y: 96, width: 832, height: 832), radius: 184)
    fill(0x404857, NSRect(x: 109, y: 114, width: 806, height: 802), radius: 172)
    fill(0x242b36, NSRect(x: 120, y: 120, width: 784, height: 784), radius: 160)
    fill(0x151510, NSRect(x: 186, y: 272, width: 652, height: 480), radius: 26)
    fill(0x201e14, NSRect(x: 198, y: 284, width: 628, height: 456), radius: 15)

    for row in 0..<17 {
        fill(0x282418, NSRect(x: 210, y: 296 + 26 * row, width: 604, height: 3))
    }

    let glyph = [
        "            XX", "          XXXX", "        XXXX  ", "      XXXX    ",
        "    XXXX    XX", "  XXXX    XXXX", "XXXX    XXXX  ", "XX    XXXX    ",
        "    XXXX      ", "  XXXX        ", "XXXX          ", "XX            "
    ]
    for (y, row) in glyph.enumerated() {
        for (x, pixel) in row.enumerated() where pixel == "X" {
            fill(0xffc56d, NSRect(x: 309 + x * 29, y: 340 + (11 - y) * 29, width: 29, height: 29))
        }
    }
    return true
}
let bitmap = NSBitmapImageRep(data: image.tiffRepresentation!)!
try bitmap.representation(using: .png, properties: [:])!
    .write(to: URL(fileURLWithPath: "src-tauri/icons/icon.png"))
