import CoreGraphics
import Foundation
import ImageIO
import SwiftUI
import UniformTypeIdentifiers

struct ImageImportSettings: View {
    @AppStorage("resizeLargeImages") private var maxPixels = 2400
    @AppStorage("convertImagesForWindows") private var convertImages = true
    @AppStorage("imageFileNames") private var fileNames = "random"

    var body: some View {
        Section {
            Picker("Resize Large Images", selection: $maxPixels) {
                Text("Off").tag(0)
                Text("1600 px").tag(1600)
                Text("2400 px").tag(2400)
            }
            .accessibilityLabel("Resize Large Images")
            Toggle("Convert HEIC, TIFF and BMP to JPEG or PNG", isOn: $convertImages)
            Picker("Image File Names", selection: $fileNames) {
                Text("Random").tag("random")
                Text("Date and Time").tag("date")
                Text("Note Title").tag("title")
            }
            .accessibilityLabel("Image File Names")
        } header: {
            Text("Images")
        } footer: {
            Text("Windows can’t show HEIC or TIFF images.")
        }
    }
}

struct ImportedImage {
    let data: Data
    let ext: String

    static func detected(data: Data, fallbackExtension: String) -> ImportedImage {
        let source = CGImageSourceCreateWithData(data as CFData, nil)
        let identifier = source.flatMap { CGImageSourceGetType($0) }
        let ext = identifier.flatMap { UTType($0 as String)?.preferredFilenameExtension } ?? fallbackExtension
        return ImportedImage(data: data, ext: ext)
    }

    func resized(maxPixels: Int, convert: Bool = true) -> ImportedImage {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              CGImageSourceGetCount(source) == 1,
              let identifier = CGImageSourceGetType(source),
              let type = UTType(identifier as String),
              [.png, .jpeg, .heic, .heif, .tiff, .bmp].contains(type),
              type != .png || !isAnimatedPNG,
              let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [String: Any],
              let width = properties[kCGImagePropertyPixelWidth as String] as? Int,
              let height = properties[kCGImagePropertyPixelHeight as String] as? Int else { return self }

        let maxDimension = max(width, height)
        guard maxDimension > 0 else { return self }
        let mustConvert = convert && [UTType.heic, .heif, .tiff, .bmp].contains(type)
        let needsResize = maxPixels > 0 && maxDimension > maxPixels
        guard mustConvert || needsResize else { return self }

        let targetMaxPixels = needsResize ? maxPixels : maxDimension
        guard let thumbnail = CGImageSourceCreateThumbnailAtIndex(source, 0, [
                  kCGImageSourceCreateThumbnailFromImageAlways: true,
                  kCGImageSourceCreateThumbnailWithTransform: true,
                  kCGImageSourceThumbnailMaxPixelSize: targetMaxPixels
              ] as CFDictionary) else { return self }

        let preservesAlpha = [.first, .last, .premultipliedFirst, .premultipliedLast].contains(thumbnail.alphaInfo)
        let outputType: UTType = type == .png || (type != .jpeg && preservesAlpha) ? .png : .jpeg
        guard let output = CFDataCreateMutable(nil, 0),
              let destination = CGImageDestinationCreateWithData(output, outputType.identifier as CFString, 1, nil)
        else { return self }
        // Encode only the transformed pixels, without copying original EXIF or GPS metadata.
        CGImageDestinationAddImage(destination, thumbnail, [
            kCGImageDestinationLossyCompressionQuality: 0.85
        ] as CFDictionary)
        guard CGImageDestinationFinalize(destination) else { return self }
        return ImportedImage(data: output as Data, ext: outputType == .png ? "png" : "jpg")
    }

    private var isAnimatedPNG: Bool {
        data.withUnsafeBytes { (bytes: UnsafeRawBufferPointer) in
            var offset = 8
            while offset + 12 <= bytes.count {
                let length = bytes[offset..<offset + 4].reduce(0) { ($0 << 8) | Int($1) }
                if bytes[offset + 4..<offset + 8].elementsEqual([97, 99, 84, 76]) { return true } // acTL
                offset += length + 12
            }
            return false
        }
    }

    func store(core: NotepadCore, noteID: String) throws -> String {
        let defaults = UserDefaults.standard
        let maxPixels = defaults.object(forKey: "resizeLargeImages") as? Int ?? 2400
        let convert = defaults.object(forKey: "convertImagesForWindows") as? Bool ?? true
        let image = resized(maxPixels: maxPixels, convert: convert)
        let base: String?
        switch defaults.string(forKey: "imageFileNames") {
        case "date":
            let formatter = DateFormatter()
            formatter.locale = Locale(identifier: "en_US_POSIX")
            formatter.dateFormat = "yyyy-MM-dd HH-mm-ss"
            base = formatter.string(from: Date())
        case "title":
            base = try core.readNote(id: noteID).summary.title
        default:
            base = nil
        }
        return try core.addAssetNamed(noteId: noteID, bytes: image.data, ext: image.ext, preferredBase: base)
    }

    static func markdown(path: String) -> String {
        let allowed = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789/-._~")
        return "![](\(path.addingPercentEncoding(withAllowedCharacters: allowed) ?? path))"
    }
}
