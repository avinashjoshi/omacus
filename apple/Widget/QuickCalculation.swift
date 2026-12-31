import SwiftUI
import WidgetKit

struct QuickCalculation: View {
    static let url = URL(string: "omacus://quick")!

    static func matches(_ candidate: URL) -> Bool {
        candidate.absoluteString == url.absoluteString
    }

    static func icon(in bundle: Bundle) -> UIImage? {
        guard let path = bundle.path(forResource: "icon-256", ofType: "png") else { return nil }
        return UIImage(contentsOfFile: path)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.gap) {
            HStack {
                if let icon = Self.icon(in: .main) {
                    Image(uiImage: icon)
                        .resizable()
                        .frame(width: Theme.touch, height: Theme.touch)
                }
                Spacer()
                Image(systemName: "square.and.pencil")
                    .font(Theme.display)
                    .foregroundStyle(Color(Theme.accent))
                    .widgetAccentable()
            }
            Spacer(minLength: 0)
            Text("Quick calculation")
                .font(Theme.display)
                .foregroundStyle(Color(Theme.fg))
                .lineLimit(2)
                .minimumScaleFactor(0.65)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Quick calculation in Omacus")
    }
}
