import SwiftUI

enum Theme {
    static let touch: CGFloat = 44
    static let inset: CGFloat = 16
    static let gap: CGFloat = 8
    static let mono = UIFont(name: "JetBrainsMono-Regular", size: 16)
        ?? UIFont.monospacedSystemFont(ofSize: 16, weight: .regular)
    static let label = Font.custom("Inter-Regular", size: 14, relativeTo: .body)
    static let title = Font.custom("Inter-Regular", size: 16, relativeTo: .headline)
    static let display = Font.custom("Inter-Regular", size: 22, relativeTo: .title2).bold()
    static let caption = Font.custom("Inter-Regular", size: 12, relativeTo: .caption)

    static func color(_ light: Int, _ dark: Int) -> UIColor {
        UIColor { traits in
            let value = traits.userInterfaceStyle == .dark ? dark : light
            return UIColor(red: CGFloat(value >> 16) / 255,
                           green: CGFloat((value >> 8) & 255) / 255,
                           blue: CGFloat(value & 255) / 255, alpha: 1)
        }
    }
}
