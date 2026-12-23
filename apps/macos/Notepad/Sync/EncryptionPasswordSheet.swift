import SwiftUI

@MainActor
struct EncryptionPasswordSheet: View {
    enum Mode: String, Identifiable {
        case enable, change, disable

        var id: Self { self }

        var title: String {
            switch self {
            case .enable: return "Encrypt Synced Data"
            case .change: return "Change Password"
            case .disable: return "Turn Off Encryption"
            }
        }

        var actionTitle: String {
            switch self {
            case .enable: return "Turn On"
            case .change: return "Change Password"
            case .disable: return "Turn Off"
            }
        }
    }

    let mode: Mode
    let submit: (String, String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var oldPassword = ""
    @State private var newPassword = ""
    @State private var confirmation = ""
    @State private var generatedPassword: String?

    private var canSubmit: Bool {
        if mode != .enable && oldPassword.isEmpty { return false }
        if mode == .disable { return true }
        return newPassword.unicodeScalars.count >= 12 && newPassword.utf8.elementsEqual(confirmation.utf8)
    }

    private func clearPasswords() {
        oldPassword = ""
        newPassword = ""
        confirmation = ""
        generatedPassword = nil
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text(mode.title).font(.headline)
            if mode != .enable {
                SecureField(mode == .change ? "Current Password" : "Encryption Password", text: $oldPassword)
            }
            if mode == .disable {
                Text("Synced data will be stored unencrypted.")
            } else {
                SecureField(mode == .enable ? "Encryption Password" : "New Password", text: $newPassword)
                SecureField("Confirm Password", text: $confirmation)
                Button("Generate Password") {
                    let password = generateSyncPassphrase()
                    newPassword = password
                    confirmation = password
                    generatedPassword = password
                }
                if let generatedPassword, newPassword == generatedPassword {
                    Text(generatedPassword)
                        .font(.body.monospaced())
                        .textSelection(.enabled)
                }
                Text("Use at least 12 characters.")
                    .foregroundStyle(.secondary)
                Text("If you forget this password, the synced data can’t be recovered.")
            }
            HStack {
                Spacer()
                Button("Cancel") {
                    clearPasswords()
                    dismiss()
                }
                .keyboardShortcut(.cancelAction)
                Button(mode.actionTitle, role: mode == .disable ? .destructive : nil) {
                    let submittedOldPassword = oldPassword
                    let submittedNewPassword = newPassword
                    clearPasswords()
                    submit(submittedOldPassword, submittedNewPassword)
                    dismiss()
                }
                .keyboardShortcut(.defaultAction)
                .disabled(!canSubmit)
            }
        }
        .padding(24)
        .frame(width: 420)
    }
}
