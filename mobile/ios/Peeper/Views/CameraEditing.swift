import PeeperKit
import SwiftUI

/// A pending edit of one camera, started from the camera screen's menu or a grid tile's menu.
enum CameraEdit: Identifiable {
    case rename(CameraRow)
    case remove(CameraRow)

    var id: String {
        switch self {
        case .rename(let row): return "rename-\(row.id)"
        case .remove(let row): return "remove-\(row.id)"
        }
    }
}

/// Rename (an alert with a text field) and remove (a confirmation that names the camera). Errors
/// come back as a toast. `onRemoved` runs after a successful removal, for example to go back.
struct CameraEditingModifier: ViewModifier {
    @Binding var edit: CameraEdit?
    @Binding var newName: String
    var onRemoved: () -> Void = {}
    @EnvironmentObject private var store: EngineStore
    @State private var message: String?

    func body(content: Content) -> some View {
        content
            .alert(L10n.text("camera.rename.title"), isPresented: isRenaming) {
                TextField(L10n.text("add.lan.name"), text: $newName)
                Button(L10n.text("action.save")) { rename() }
                    .disabled(newName.trimmingCharacters(in: .whitespaces).isEmpty)
                Button(L10n.text("action.cancel"), role: .cancel) { edit = nil }
            }
            .confirmationDialog(removeTitle, isPresented: isRemoving, titleVisibility: .visible) {
                Button(L10n.text("action.remove"), role: .destructive) { remove() }
                Button(L10n.text("action.cancel"), role: .cancel) { edit = nil }
            } message: {
                Text(L10n.text("camera.remove.body"))
            }
            .toast($message)
    }

    private var isRenaming: Binding<Bool> {
        Binding(get: { if case .rename = edit { return true } else { return false } },
                set: { if !$0 { edit = nil } })
    }

    private var isRemoving: Binding<Bool> {
        Binding(get: { if case .remove = edit { return true } else { return false } },
                set: { if !$0 { edit = nil } })
    }

    private var removeTitle: String {
        if case .remove(let row) = edit { return L10n.format("camera.remove.title", row.name) }
        return ""
    }

    private func rename() {
        guard case .rename(let row) = edit else { return }
        let name = newName.trimmingCharacters(in: .whitespaces)
        edit = nil
        Task {
            do { try await store.renameCamera(id: row.id, name: name) } catch { message = ErrorText.message(error) }
        }
    }

    private func remove() {
        guard case .remove(let row) = edit else { return }
        edit = nil
        Task {
            do {
                try await store.removeCamera(id: row.id)
                onRemoved()
            } catch {
                message = ErrorText.message(error)
            }
        }
    }
}

extension View {
    /// Adds the rename and remove dialogs for `edit`.
    func cameraEditing(
        _ edit: Binding<CameraEdit?>,
        newName: Binding<String>,
        onRemoved: @escaping () -> Void = {}
    ) -> some View {
        modifier(CameraEditingModifier(edit: edit, newName: newName, onRemoved: onRemoved))
    }
}

/// The Rename and Remove buttons, shared by the camera screen's menu and a tile's context menu.
struct CameraEditButtons: View {
    let row: CameraRow
    @Binding var edit: CameraEdit?
    @Binding var newName: String

    var body: some View {
        Button {
            newName = row.name
            edit = .rename(row)
        } label: {
            Label(L10n.text("camera.rename"), systemImage: "pencil")
        }
        Button(role: .destructive) { edit = .remove(row) } label: {
            Label(L10n.text("camera.remove"), systemImage: "trash")
        }
    }
}

/// Features the desktop has and the phone does not yet (owner D12), shown disabled with
/// "Not on mobile yet" so people know they are not missing a hidden setting.
struct MissingFeatureItems: View {
    let hasPtz: Bool

    var body: some View {
        ForEach(MissingFeature.cues(hasPtz: hasPtz)) { feature in
            Button {} label: {
                Label(L10n.format("missing.item", L10n.text(feature.labelKey)), systemImage: feature.symbolName)
            }
            .disabled(true)
        }
    }
}
