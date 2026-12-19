import SwiftUI

struct PreviewPreferences: Equatable {
    var font: String
    var size: Double
    var width: String

    static func load(defaults: UserDefaults = .standard, legacySize: Double) -> Self {
        let font = defaults.string(forKey: "previewFont") ?? "system"
        let width = defaults.string(forKey: "previewWidth") ?? "medium"
        let storedSize = (defaults.object(forKey: "previewFontSize") as? NSNumber)?.doubleValue
        let rawSize = storedSize ?? legacySize
        let size = rawSize.isFinite ? min(max(rawSize, 10), 34) : 17
        let preferences = Self(
            font: ["system", "serif", "monospace"].contains(font) ? font : "system",
            size: (size * 10).rounded() / 10,
            width: ["narrow", "medium", "wide", "full"].contains(width) ? width : "medium"
        )
        // Persist the inherited size immediately so later editor changes cannot affect it.
        if storedSize == nil {
            preferences.save(defaults: defaults)
        }
        return preferences
    }

    func save(defaults: UserDefaults = .standard) {
        defaults.set(font, forKey: "previewFont")
        defaults.set(size, forKey: "previewFontSize")
        defaults.set(width, forKey: "previewWidth")
    }

    var style: PreviewStyle {
        #if os(iOS)
        let renderWidth = width == "medium" ? "medium-ios" : width
        #else
        let renderWidth = width == "medium" ? "medium-macos" : width
        #endif
        return PreviewStyle(font: font, fontSize: size, width: renderWidth)
    }
}

struct PreviewAppearanceSettings: View {
    @Binding var preferences: PreviewPreferences

    var body: some View {
        Picker("Preview Font", selection: $preferences.font) {
            Text("System").tag("system")
            Text("Serif").tag("serif")
            Text("Monospace").tag("monospace")
        }
        .accessibilityLabel("Preview Font")

        Stepper(value: $preferences.size, in: 10...34, step: 1) {
            Text("Preview Font Size: \(preferences.size, format: .number) px")
        }
        .accessibilityLabel("Preview Font Size")
        .accessibilityValue(Text("\(preferences.size, format: .number) px"))

        Picker("Preview Width", selection: $preferences.width) {
            Text("Narrow").tag("narrow")
            Text("Medium").tag("medium")
            Text("Wide").tag("wide")
            Text("Full").tag("full")
        }
        .accessibilityLabel("Preview Width")
    }
}
