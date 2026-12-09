import PeeperKit
import SwiftUI

/// A camera's state: a coloured dot, an SF Symbol and the state word, so it is never colour alone.
struct StateBadge: View {
    let state: TileKind
    @ScaledMetric(relativeTo: .caption) private var dotSize: CGFloat = 8

    var body: some View {
        HStack(spacing: 4) {
            Circle()
                .fill(Hearth.tone(state.tone))
                .frame(width: dotSize, height: dotSize)
            Image(systemName: state.symbolName)
            Text(L10n.text(state.labelKey))
        }
        .font(.caption.weight(.medium))
        .foregroundStyle(Hearth.tone(state.tone))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(L10n.text(state.labelKey))
    }
}
