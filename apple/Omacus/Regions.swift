import SwiftUI

struct Regions: Equatable {
    var occlusions: [CGRect] = []
    var division: CGRect?

    func panes(in size: CGSize, collapsed: Bool) -> (sidebar: CGRect?, page: CGRect, canCollapse: Bool) {
        var area = CGRect(origin: .zero, size: size)
        for block in occlusions where block.intersects(area) {
            let hit = block.intersection(area)
            if hit.height <= hit.width {
                area = area.divided(atDistance: hit.height, from: hit.midY < area.midY ? .minYEdge : .maxYEdge).remainder
            } else {
                area = area.divided(atDistance: hit.width, from: hit.midX < area.midX ? .minXEdge : .maxXEdge).remainder
            }
        }
        if let fold = division, fold.intersects(area) {
            let split = fold.intersection(area)
            if fold.height > fold.width {
                let left = area.divided(atDistance: split.minX - area.minX, from: .minXEdge).slice
                let right = area.divided(atDistance: area.maxX - split.maxX, from: .maxXEdge).slice
                if right.width >= 260 {
                    return (left.width >= 160 ? left : nil, right, false)
                }
                return (nil, left.width > right.width ? left : right, false)
            }
            let top = area.divided(atDistance: split.minY - area.minY, from: .minYEdge).slice
            let bottom = area.divided(atDistance: area.maxY - split.maxY, from: .maxYEdge).slice
            area = top.height >= bottom.height ? top : bottom
        }
        guard area.width >= 680 else { return (nil, area, false) }
        if collapsed { return (nil, area, true) }
        let pair = area.divided(atDistance: 240, from: .minXEdge)
        return (pair.slice, pair.remainder, true)
    }
}

struct RegionReader: UIViewRepresentable {
    @Binding var regions: Regions

    final class Probe: UIView {
        var changed: ((Regions) -> Void)?

        override func updateConstraints() {
            if #available(iOS 27.1, *) {
                let value = Regions(occlusions: reservedRegions(kind: .occlusion).map(\.frame),
                                    division: reservedRegions(kind: .division).first?.frame)
                DispatchQueue.main.async { [weak self] in self?.changed?(value) }
            }
            super.updateConstraints()
        }
    }

    func makeUIView(context: Context) -> Probe {
        let probe = Probe()
        probe.isUserInteractionEnabled = false
        probe.changed = { if regions != $0 { regions = $0 } }
        return probe
    }

    func updateUIView(_ view: Probe, context: Context) {
        view.setNeedsUpdateConstraints()
    }
}
