#if os(iOS)
import UIKit
typealias PlatformColor = UIColor
#else
import AppKit
typealias PlatformColor = NSColor
#endif

extension PlatformColor {
    /// 解析 `#RGB`、`#RRGGBB` 或 `#RRGGBBAA` 十六進位色碼（不區分大小寫）
    convenience init?(hex: String) {
        var cleaned = hex.trimmingCharacters(in: .whitespacesAndNewlines)
        if cleaned.hasPrefix("#") {
            cleaned.removeFirst()
        }

        let r: CGFloat
        let g: CGFloat
        let b: CGFloat
        let a: CGFloat

        switch cleaned.count {
        case 3:
            guard let value = UInt32(cleaned, radix: 16) else { return nil }
            r = CGFloat((value >> 8) & 0xF) / 15.0
            g = CGFloat((value >> 4) & 0xF) / 15.0
            b = CGFloat(value & 0xF) / 15.0
            a = 1.0
        case 6:
            guard let value = UInt32(cleaned, radix: 16) else { return nil }
            r = CGFloat((value >> 16) & 0xFF) / 255.0
            g = CGFloat((value >> 8) & 0xFF) / 255.0
            b = CGFloat(value & 0xFF) / 255.0
            a = 1.0
        case 8:
            guard let value = UInt32(cleaned, radix: 16) else { return nil }
            r = CGFloat((value >> 24) & 0xFF) / 255.0
            g = CGFloat((value >> 16) & 0xFF) / 255.0
            b = CGFloat((value >> 8) & 0xFF) / 255.0
            a = CGFloat(value & 0xFF) / 255.0
        default:
            return nil
        }

        #if os(iOS)
        self.init(red: r, green: g, blue: b, alpha: a)
        #else
        self.init(srgbRed: r, green: g, blue: b, alpha: a)
        #endif
    }
}
