import SwiftUI

/// A short message at the bottom of the screen that goes away by itself, used where an alert
/// would interrupt for nothing (a saved snapshot). VoiceOver reads it out when it appears.
struct ToastModifier: ViewModifier {
    @Binding var message: String?

    func body(content: Content) -> some View {
        content.overlay(alignment: .bottom) {
            if let message {
                Text(message)
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(Hearth.text)
                    .padding(.horizontal, 16).padding(.vertical, 10)
                    .background(Hearth.bgRaised, in: Capsule())
                    .overlay(Capsule().stroke(Hearth.border, lineWidth: 1))
                    .padding(.bottom, 24)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
                    .onTapGesture { self.message = nil }
                    .task(id: message) {
                        UIAccessibility.post(notification: .announcement, argument: message)
                        try? await Task.sleep(nanoseconds: 3_000_000_000)
                        withAnimation { self.message = nil }
                    }
            }
        }
        .animation(.easeOut(duration: 0.2), value: message)
    }
}

extension View {
    /// Shows `message` as a toast for three seconds, then sets it back to nil.
    func toast(_ message: Binding<String?>) -> some View {
        modifier(ToastModifier(message: message))
    }
}
