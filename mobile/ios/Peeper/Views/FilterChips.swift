import PeeperKit
import SwiftUI

/// One row of filter chips. The selected chip is heavier, underlined and announced as selected, so
/// the choice is never colour alone (1.4.1).
struct FilterChips<Filter: Identifiable>: View where Filter.ID == String {
    let filters: [Filter]
    let count: (Filter) -> Int
    let label: (Filter) -> String
    @Binding var selection: Filter

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(filters) { filter in
                    let selected = filter.id == selection.id
                    Button {
                        selection = filter
                    } label: {
                        VStack(spacing: 4) {
                            Text(L10n.format("chip.withCount", label(filter), count(filter)))
                                .font(.subheadline.weight(selected ? .semibold : .regular))
                            Rectangle()
                                .fill(selected ? Hearth.accent : .clear)
                                .frame(height: 2)
                        }
                        .foregroundStyle(selected ? Hearth.accent : Hearth.textMuted)
                        .padding(.horizontal, 4)
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(selected ? .isSelected : [])
                }
            }
            .padding(.horizontal, 16)
        }
    }
}
