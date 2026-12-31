import SwiftUI
import WidgetKit

private struct Entry: TimelineEntry {
    let date = Date()
}

private struct Provider: TimelineProvider {
    func placeholder(in context: Context) -> Entry { Entry() }

    func getSnapshot(in context: Context, completion: @escaping (Entry) -> Void) {
        completion(Entry())
    }

    func getTimeline(in context: Context, completion: @escaping (Timeline<Entry>) -> Void) {
        completion(Timeline(entries: [Entry()], policy: .never))
    }
}

@main
struct QuickWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: "QuickCalculation", provider: Provider()) { _ in
            QuickCalculation()
                .containerBackground(for: .widget) { Color(Theme.bg) }
                .widgetURL(QuickCalculation.url)
        }
        .configurationDisplayName("Quick calculation")
        .description("Start a new line in Omacus on this device.")
        .supportedFamilies([.systemSmall])
    }
}
