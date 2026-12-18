import ImageIO
import UIKit
import UniformTypeIdentifiers
import XCTest
@testable import Notepad

final class ImageImportTests: XCTestCase {
    func testResizeKeepsPNGAndNeverEnlarges() throws {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        format.opaque = false
        let original = UIGraphicsImageRenderer(size: CGSize(width: 80, height: 40), format: format)
            .pngData { context in
                UIColor.red.setFill()
                context.fill(CGRect(x: 0, y: 0, width: 20, height: 20))
            }
        let image = ImportedImage(data: original, ext: "png")
        XCTAssertEqual(ImportedImage.detected(data: original, fallbackExtension: "").ext, "png")
        XCTAssertEqual(image.resized(maxPixels: 100).data, original)
        XCTAssertEqual(image.resized(maxPixels: 0).data, original)
        let resized = image.resized(maxPixels: 40)
        XCTAssertEqual(resized.ext, "png")
        let decoded = try XCTUnwrap(UIImage(data: resized.data)?.cgImage)
        XCTAssertEqual(decoded.width, 40)
        XCTAssertEqual(decoded.height, 20)
        XCTAssertTrue([.first, .last, .premultipliedFirst, .premultipliedLast].contains(decoded.alphaInfo))
        XCTAssertEqual(ImportedImage.markdown(path: "assets/id/圖片 (🐹).png"),
                       "![](assets/id/%E5%9C%96%E7%89%87%20%28%F0%9F%90%B9%29.png)")
    }

    func testResizedJPEGUsesEXIFOrientationAndRemovesGPS() throws {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        format.opaque = true
        let image = UIGraphicsImageRenderer(size: CGSize(width: 80, height: 40), format: format)
            .image { context in
                UIColor.red.setFill()
                context.fill(CGRect(x: 0, y: 0, width: 80, height: 40))
            }
        let pixels = try XCTUnwrap(image.cgImage)
        let bytes = try XCTUnwrap(CFDataCreateMutable(nil, 0))
        let destination = try XCTUnwrap(CGImageDestinationCreateWithData(
            bytes, UTType.jpeg.identifier as CFString, 1, nil
        ))
        CGImageDestinationAddImage(destination, pixels, [
            kCGImagePropertyOrientation as String: 6,
            kCGImagePropertyGPSDictionary as String: [
                kCGImagePropertyGPSLatitude as String: 25.0,
                kCGImagePropertyGPSLatitudeRef as String: "N",
                kCGImagePropertyGPSLongitude as String: 121.0,
                kCGImagePropertyGPSLongitudeRef as String: "E"
            ]
        ] as CFDictionary)
        XCTAssertTrue(CGImageDestinationFinalize(destination))
        let resized = ImportedImage(data: bytes as Data, ext: "jpg").resized(maxPixels: 40)
        let source = try XCTUnwrap(CGImageSourceCreateWithData(resized.data as CFData, nil))
        let decoded = try XCTUnwrap(CGImageSourceCreateImageAtIndex(source, 0, nil))
        XCTAssertEqual(resized.ext, "jpg")
        XCTAssertEqual(decoded.width, 20)
        XCTAssertEqual(decoded.height, 40)
        let properties = try XCTUnwrap(CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [String: Any])
        XCTAssertNil(properties[kCGImagePropertyGPSDictionary as String])
        XCTAssertEqual(properties[kCGImagePropertyOrientation as String] as? Int ?? 1, 1)
    }

}
