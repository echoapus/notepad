import AppKit
import Foundation
import UniformTypeIdentifiers

/// 從剪貼簿或拖放事件中擷取出的圖片資料負載
enum EditorImagePayload {
    /// 一或多個本機圖片檔案網址
    case fileURLs([URL])
    /// 已轉換為 PNG 格式的點陣圖資料
    case pngData(Data)
}

/// 負責辨識剪貼簿／拖放中的圖片檔案與點陣圖資料，並透過 `NSBitmapImageRep` 轉換為 PNG
enum EditorImagePasteboard {
    private static let rasterPasteboardTypes: [NSPasteboard.PasteboardType] = [
        .png,
        .tiff,
        NSPasteboard.PasteboardType("public.jpeg"),
        NSPasteboard.PasteboardType("com.compuserve.gif"),
        NSPasteboard.PasteboardType("org.webmproject.webp"),
        NSPasteboard.PasteboardType("public.heic"),
        NSPasteboard.PasteboardType("public.heif"),
        NSPasteboard.PasteboardType("com.microsoft.bmp"),
    ]

    private static let nonPNGConversionTypes: [NSPasteboard.PasteboardType] = [
        .tiff,
        NSPasteboard.PasteboardType("public.jpeg"),
        NSPasteboard.PasteboardType("com.compuserve.gif"),
        NSPasteboard.PasteboardType("org.webmproject.webp"),
        NSPasteboard.PasteboardType("public.heic"),
        NSPasteboard.PasteboardType("public.heif"),
        NSPasteboard.PasteboardType("com.microsoft.bmp"),
    ]

    /// 供拖放階段（draggingEntered / draggingUpdated）快速判斷是否包含可匯入圖片，不執行解碼
    static func hasImportableImage(in pasteboard: NSPasteboard) -> Bool {
        let fileURLs = readFileURLs(from: pasteboard)
        if !fileURLs.isEmpty {
            return fileURLs.contains { isImageFileURL($0) }
        }

        if isRichTextOrTabularPaste(pasteboard) {
            return false
        }

        return pasteboard.availableType(from: rasterPasteboardTypes) != nil
    }

    /// 讀取剪貼簿或拖放事件中的所有圖片檔案網址
    static func imageFileURLs(from pasteboard: NSPasteboard) -> [URL] {
        readFileURLs(from: pasteboard).filter { isImageFileURL($0) }
    }

    /// 擷取可匯入的圖片負載；若非圖片（例如一般純文字或非圖片檔案）回傳 `nil` 讓編輯器走純文字流程
    static func extractPayload(from pasteboard: NSPasteboard) -> EditorImagePayload? {
        // 優先處理檔案網址（例如從 Finder 複製或拖放圖片檔），避免誤取 Finder 檔案圖示
        let fileURLs = readFileURLs(from: pasteboard)
        if !fileURLs.isEmpty {
            let imageURLs = fileURLs.filter { isImageFileURL($0) }
            return imageURLs.isEmpty ? nil : .fileURLs(imageURLs)
        }

        // 試算表／富文本複製時常附帶預覽 TIFF，優先保留純文字貼上行為
        if isRichTextOrTabularPaste(pasteboard) {
            return nil
        }

        if let pngData = extractPNGData(from: pasteboard) {
            return .pngData(pngData)
        }

        return nil
    }

    /// 判斷本機網址是否為圖片檔案（排除資料夾）
    static func isImageFileURL(_ url: URL) -> Bool {
        guard url.isFileURL else { return false }
        let resolvedURL = url.resolvingSymlinksInPath()
        let values = try? resolvedURL.resourceValues(forKeys: [.isDirectoryKey, .contentTypeKey])
        if values?.isDirectory == true {
            return false
        }
        if let contentType = values?.contentType {
            return contentType.conforms(to: .image)
        }
        let ext = resolvedURL.pathExtension
        guard !ext.isEmpty, let type = UTType(filenameExtension: ext) else {
            return false
        }
        return type.conforms(to: .image)
    }

    /// 從剪貼簿擷取點陣圖資料並透過 `NSBitmapImageRep` 轉成 PNG
    static func extractPNGData(from pasteboard: NSPasteboard) -> Data? {
        if let rawPNG = pasteboard.data(forType: .png),
           !rawPNG.isEmpty,
           NSBitmapImageRep(data: rawPNG) != nil
        {
            return rawPNG
        }

        for type in nonPNGConversionTypes {
            if let data = pasteboard.data(forType: type),
               !data.isEmpty,
               let png = pngData(fromImageData: data)
            {
                return png
            }
        }

        // 若剪貼簿沒有純文字或文件格式（避免誤將 PDF 文字轉成圖片），嘗試透過 NSImage 轉為 PNG
        if pasteboard.availableType(from: [.string, .rtf, .rtfd, .html, .pdf]) == nil,
           let image = NSImage(pasteboard: pasteboard),
           let png = pngData(from: image)
        {
            return png
        }

        return nil
    }

    /// 透過 `NSBitmapImageRep` 將任意支援的圖片位元組資料轉成 PNG
    static func pngData(fromImageData data: Data) -> Data? {
        if let bitmap = NSBitmapImageRep(data: data),
           let png = bitmap.representation(using: .png, properties: [:])
        {
            return png
        }
        guard let image = NSImage(data: data) else {
            return nil
        }
        return pngData(from: image)
    }

    /// 透過 `NSBitmapImageRep` 將 `NSImage` 轉成 PNG
    static func pngData(from image: NSImage) -> Data? {
        if let cgImage = image.cgImage(forProposedRect: nil, context: nil, hints: nil) {
            let bitmap = NSBitmapImageRep(cgImage: cgImage)
            if let png = bitmap.representation(using: .png, properties: [:]) {
                return png
            }
        }
        if let tiffData = image.tiffRepresentation,
           let bitmap = NSBitmapImageRep(data: tiffData)
        {
            return bitmap.representation(using: .png, properties: [:])
        }
        return nil
    }

    // MARK: - Private Helpers

    private static func readFileURLs(from pasteboard: NSPasteboard) -> [URL] {
        let options: [NSPasteboard.ReadingOptionKey: Any] = [
            .urlReadingFileURLsOnly: true,
        ]
        return (pasteboard.readObjects(forClasses: [NSURL.self], options: options) as? [URL]) ?? []
    }

    private static func isRichTextOrTabularPaste(_ pasteboard: NSPasteboard) -> Bool {
        pasteboard.availableType(from: [.string]) != nil
            && pasteboard.availableType(from: [.rtf, .rtfd, .tabularText]) != nil
    }
}
