import PeeperKit
import SwiftUI

/// Add a camera: segmented LAN / Cloud. LAN shows per-field validation after the first submit.
/// Discovery fills the form via `LanForm.apply`; the stream paths sit in an Advanced section most
/// people skip. Cloud has a brand picker, account, secret and region, then a second step for the
/// verification code. Fields carry content types so Password AutoFill and code AutoFill work.
struct AddCameraView: View {
    enum Mode: String, CaseIterable, Identifiable {
        case lan, cloud
        var id: String { rawValue }
        var labelKey: String { "add.mode.\(rawValue)" }
    }

    @EnvironmentObject private var store: EngineStore
    @Environment(\.dismiss) private var dismiss

    @State private var mode: Mode
    @State private var form = LanForm()
    @State private var submitted = false
    @State private var discovering = false
    @State private var discoveryDone = false
    @State private var discovered: [DiscoveredCamera] = []

    @State private var brand: CloudBrand = .ezviz
    @State private var account = ""
    @State private var secret = ""
    @State private var region = ""
    @State private var challengeId: String?
    @State private var code = ""

    @State private var errorText: String?
    @State private var busy = false

    init(mode: Mode = .lan) {
        _mode = State(initialValue: mode)
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Picker(L10n.text("add.title"), selection: $mode) {
                        ForEach(Mode.allCases) { Text(L10n.text($0.labelKey)).tag($0) }
                    }
                    .pickerStyle(.segmented)
                }
                switch mode {
                case .lan: lanSections
                case .cloud: cloudSections
                }
                if let errorText {
                    Section {
                        Label(errorText, systemImage: "exclamationmark.triangle")
                            .foregroundStyle(Hearth.tone(.bad))
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(Hearth.bgApp)
            .navigationTitle(L10n.text("add.title"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(L10n.text("action.cancel")) { dismiss() }
                }
            }
            .onChange(of: mode) { _ in errorText = nil }
        }
    }

    // MARK: LAN

    private var problems: [LanForm.Problem] { submitted ? form.problems : [] }

    @ViewBuilder private var lanSections: some View {
        Section(footer: LocalNetworkNotice()) {
            Button {
                discover()
            } label: {
                Label(L10n.text(discovering ? "add.discover.searching" : "add.discover.action"),
                      systemImage: "dot.radiowaves.left.and.right")
            }
            .disabled(discovering || busy)
            ForEach(discovered, id: \.host) { camera in
                Button {
                    form.apply(discoveredHost: camera.host, onvifPort: camera.onvifPort, name: camera.name)
                } label: {
                    Text(L10n.format("add.discover.item",
                                     camera.name.isEmpty ? L10n.text("add.discover.unnamed") : camera.name,
                                     Int(camera.onvifPort)))
                }
            }
            if discoveryDone && discovered.isEmpty {
                Text(L10n.text("add.discover.empty")).foregroundStyle(Hearth.textMuted)
            }
        }
        Section {
            field("add.lan.name", text: $form.name, errors: [.nameRequired])
            field("add.lan.host", text: $form.host, errors: [.hostRequired, .hostInvalid], keyboard: .URL)
            field("add.lan.rtspPort", text: $form.rtspPort, errors: [.rtspPortInvalid],
                  keyboard: .numberPad, prompt: L10n.format("add.lan.portDefault", Int(LanForm.defaultRtspPort)))
            field("add.lan.onvifPort", text: $form.onvifPort, errors: [.onvifPortInvalid],
                  keyboard: .numberPad, prompt: L10n.format("add.lan.portDefault", Int(LanForm.defaultOnvifPort)))
            field("add.lan.username", text: $form.username, errors: [], prompt: L10n.text("add.lan.optional"),
                  contentType: .username)
            SecureField(L10n.text("add.lan.password"), text: $form.password,
                        prompt: Text(L10n.text("add.lan.optional")))
                .textContentType(.password)
        }
        Section(header: Text(L10n.text("add.advanced")), footer: Text(L10n.text("add.advanced.footer"))) {
            field("add.lan.mainPath", text: $form.mainPath, errors: [], prompt: L10n.text("add.lan.optional"))
            field("add.lan.subPath", text: $form.subPath, errors: [], prompt: L10n.text("add.lan.optional"))
        }
        Section {
            Button(L10n.text("action.add")) { submitLan() }
                .disabled(busy)
        }
    }

    /// A labelled text field with its validation message underneath. The message is text, not
    /// only a red border.
    private func field(_ key: String, text: Binding<String>, errors: [LanForm.Problem],
                       keyboard: UIKeyboardType = .default, prompt: String? = nil,
                       contentType: UITextContentType? = nil) -> some View {
        let failing = errors.first { problems.contains($0) }
        return VStack(alignment: .leading, spacing: 4) {
            TextField(L10n.text(key), text: text, prompt: prompt.map { Text($0) })
                .keyboardType(keyboard)
                .textContentType(contentType)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
            if let failing {
                Text(L10n.text(failing.messageKey))
                    .font(.caption)
                    .foregroundStyle(Hearth.tone(.bad))
            }
        }
    }

    private func discover() {
        discovering = true
        discoveryDone = false
        Task {
            discovered = await store.discoverLan(timeoutMs: 4000)
            discovering = false
            discoveryDone = true
        }
    }

    private func submitLan() {
        submitted = true
        errorText = nil
        guard let input = form.input else { return }
        busy = true
        Task {
            do {
                _ = try await store.addLanCamera(input)
                dismiss()
            } catch let failure {
                errorText = ErrorText.message(failure)
            }
            busy = false
        }
    }

    // MARK: Cloud

    @ViewBuilder private var cloudSections: some View {
        if challengeId == nil {
            Section(header: Text(L10n.text("cloud.title")), footer: Text(L10n.text("cloud.help"))) {
                Picker(L10n.text("cloud.brand"), selection: $brand) {
                    Text("EZVIZ").tag(CloudBrand.ezviz)
                    Text("Imou").tag(CloudBrand.imou)
                }
                .pickerStyle(.segmented)
                TextField(L10n.text(brand == .ezviz ? "cloud.account.ezviz" : "cloud.account.imou"), text: $account)
                    .textContentType(.username)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                SecureField(L10n.text(brand == .ezviz ? "cloud.secret.ezviz" : "cloud.secret.imou"), text: $secret)
                    .textContentType(.password)
                TextField(L10n.text("cloud.region"), text: $region,
                          prompt: Text(L10n.text("cloud.region.hint")))
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
            }
            Section {
                Button(L10n.text("cloud.signIn")) { signIn() }
                    .disabled(busy || account.isEmpty || secret.isEmpty)
            }
        } else {
            Section(header: Text(L10n.text("cloud.code.title")),
                    footer: Text(L10n.text("cloud.code.hint"))) {
                TextField(L10n.text("cloud.code.field"), text: $code)
                    .keyboardType(.numberPad)
                    .textContentType(.oneTimeCode)
            }
            Section {
                Button(L10n.text("cloud.code.verify")) { verify() }
                    .disabled(busy || code.isEmpty)
            }
        }
    }

    private func signIn() {
        errorText = nil
        busy = true
        let input = CloudSignInInput(brand: brand, account: account, secret: secret,
                                     region: region)
        Task {
            await handle { try await store.signIn(input) }
            busy = false
        }
    }

    private func verify() {
        guard let id = challengeId else { return }
        errorText = nil
        busy = true
        Task {
            await handle { try await store.submitCode(challengeId: id, code: code) }
            busy = false
        }
    }

    private func handle(_ work: () async throws -> CloudSignInResult) async {
        do {
            switch try await work() {
            case .done: dismiss()
            case .needsCode(let id): challengeId = id
            }
        } catch let failure {
            errorText = ErrorText.message(failure)
        }
    }
}
