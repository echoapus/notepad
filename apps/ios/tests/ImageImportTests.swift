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

    func testTIFFIsAlwaysConvertedToCrossPlatformFormat() throws {
        let opaqueFormat = UIGraphicsImageRendererFormat()
        opaqueFormat.scale = 1
        opaqueFormat.opaque = true
        let opaqueImage = UIGraphicsImageRenderer(size: CGSize(width: 40, height: 20), format: opaqueFormat)
            .image { context in
                UIColor.blue.setFill()
                context.fill(CGRect(x: 0, y: 0, width: 40, height: 20))
            }
        let opaquePixels = try XCTUnwrap(opaqueImage.cgImage)
        let opaqueBytes = try XCTUnwrap(CFDataCreateMutable(nil, 0))
        let opaqueDest = try XCTUnwrap(CGImageDestinationCreateWithData(
            opaqueBytes, UTType.tiff.identifier as CFString, 1, nil
        ))
        CGImageDestinationAddImage(opaqueDest, opaquePixels, nil)
        XCTAssertTrue(CGImageDestinationFinalize(opaqueDest))

        let keptOpaque = ImportedImage(data: opaqueBytes as Data, ext: "tiff").resized(maxPixels: 0, convert: false)
        XCTAssertEqual(keptOpaque.data, opaqueBytes as Data)
        XCTAssertEqual(keptOpaque.ext, "tiff")

        let resizedUnconverted = ImportedImage(data: opaqueBytes as Data, ext: "tiff").resized(maxPixels: 20, convert: false)
        XCTAssertEqual(resizedUnconverted.ext, "jpg")
        let decodedResized = try XCTUnwrap(UIImage(data: resizedUnconverted.data)?.cgImage)
        XCTAssertEqual(decodedResized.width, 20)
        XCTAssertEqual(decodedResized.height, 10)

        let convertedOpaque = ImportedImage(data: opaqueBytes as Data, ext: "tiff").resized(maxPixels: 0)
        XCTAssertEqual(convertedOpaque.ext, "jpg")
        let decodedOpaque = try XCTUnwrap(UIImage(data: convertedOpaque.data)?.cgImage)
        XCTAssertEqual(decodedOpaque.width, 40)
        XCTAssertEqual(decodedOpaque.height, 20)

        let alphaFormat = UIGraphicsImageRendererFormat()
        alphaFormat.scale = 1
        alphaFormat.opaque = false
        let alphaImage = UIGraphicsImageRenderer(size: CGSize(width: 40, height: 20), format: alphaFormat)
            .image { context in
                UIColor.green.setFill()
                context.fill(CGRect(x: 0, y: 0, width: 20, height: 20))
            }
        let alphaPixels = try XCTUnwrap(alphaImage.cgImage)
        let alphaBytes = try XCTUnwrap(CFDataCreateMutable(nil, 0))
        let alphaDest = try XCTUnwrap(CGImageDestinationCreateWithData(
            alphaBytes, UTType.tiff.identifier as CFString, 1, nil
        ))
        CGImageDestinationAddImage(alphaDest, alphaPixels, nil)
        XCTAssertTrue(CGImageDestinationFinalize(alphaDest))

        let convertedAlpha = ImportedImage(data: alphaBytes as Data, ext: "tiff").resized(maxPixels: 100)
        XCTAssertEqual(convertedAlpha.ext, "png")
        let decodedAlpha = try XCTUnwrap(UIImage(data: convertedAlpha.data)?.cgImage)
        XCTAssertEqual(decodedAlpha.width, 40)
        XCTAssertEqual(decodedAlpha.height, 20)
        XCTAssertTrue([.first, .last, .premultipliedFirst, .premultipliedLast].contains(decodedAlpha.alphaInfo))
    }

}
