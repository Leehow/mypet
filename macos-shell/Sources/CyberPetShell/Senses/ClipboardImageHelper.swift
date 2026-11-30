import AppKit
import Foundation
import SwiftUI
import UniformTypeIdentifiers
import Vision

/// Handles macOS clipboard image pasting (`Cmd+V`), image file selection, normalization into
/// `<PET_HOME>/workbench/uploads/`, and off-main-thread Apple Neural Engine Vision OCR (`zh-Hans` + `en-US`).
enum ClipboardImageHelper {
    private static let imageExtensions: Set<String> = [
        "png", "jpg", "jpeg", "webp", "gif", "heic", "heif", "tiff", "tif", "bmp"
    ]

    static func uploadsDir(petHome: String) -> URL {
        let dir = URL(fileURLWithPath: petHome, isDirectory: true)
            .appendingPathComponent("workbench", isDirectory: true)
            .appendingPathComponent("uploads", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }

    /// Returns true if the system clipboard currently holds an image (screenshot, copied web/WeChat image,
    /// or copied image file URL) rather than plain text alone.
    static func clipboardHasImage() -> Bool {
        let pb = NSPasteboard.general
        // 1. Copied image file URL(s)
        if let urls = pb.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] {
            if urls.contains(where: { imageExtensions.contains($0.pathExtension.lowercased()) }) {
                return true
            }
        }
        // 2. Direct image payload (screenshots, Copy Image from browser/Preview/WeChat)
        let imageTypes: [NSPasteboard.PasteboardType] = [
            .png,
            .tiff,
            NSPasteboard.PasteboardType("public.jpeg"),
            NSPasteboard.PasteboardType("public.heic"),
            NSPasteboard.PasteboardType("org.webmproject.webp")
        ]
        if let types = pb.types, types.contains(where: { imageTypes.contains($0) }) {
            // Avoid stealing plain-text paste if an app put rich-text RTF+preview image alongside normal text
            // unless there is NO plain string (or the string is just a filename/empty).
            let plain = (pb.string(forType: .string) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            if plain.isEmpty || imageExtensions.contains((plain as NSString).pathExtension.lowercased()) {
                return true
            }
            // Browser "Copy Image" sometimes puts the image URL as string alongside `.png`/`.tiff`
            if plain.hasPrefix("http://") || plain.hasPrefix("https://") {
                return true
            }
        }
        return false
    }

    /// Saves image(s) from the clipboard into `<PET_HOME>/workbench/uploads/` as normalized PNG files.
    static func saveClipboardImages(petHome: String) -> [String] {
        let pb = NSPasteboard.general
        var saved: [String] = []

        // 1. Check copied image file URLs first (preserves multi-file copy from Finder!)
        if let urls = pb.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] {
            for url in urls where imageExtensions.contains(url.pathExtension.lowercased()) {
                if let img = NSImage(contentsOf: url), let path = saveNormalizedPNG(img, petHome: petHome, prefix: "paste") {
                    saved.append(path)
                }
            }
            if !saved.isEmpty {
                return saved
            }
        }

        // 2. Direct clipboard image (macOS Cmd+Ctrl+Shift+4 screenshot, Copy Image, etc.)
        if let img = NSImage(pasteboard: pb), let path = saveNormalizedPNG(img, petHome: petHome, prefix: "paste") {
            saved.append(path)
        }
        return saved
    }

    /// Opens native macOS file picker filtered to images and saves normalized PNG copies into uploads/.
    @MainActor
    static func pickImagesViaOpenPanel(petHome: String) -> [String] {
        let panel = NSOpenPanel()
        panel.title = "选择要发给大肥鱼的图片"
        panel.allowedContentTypes = [.image]
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        guard panel.runModal() == .OK else { return [] }
        var saved: [String] = []
        for url in panel.urls {
            if let img = NSImage(contentsOf: url), let path = saveNormalizedPNG(img, petHome: petHome, prefix: "pick") {
                saved.append(path)
            }
        }
        return saved
    }

    /// Normalizes an NSImage (caps longest edge at 1600px for crisp fast OCR & Vision LLM) and writes PNG.
    static func saveNormalizedPNG(_ image: NSImage, petHome: String, prefix: String) -> String? {
        var proposedRect = NSRect(origin: .zero, size: image.size)
        guard let cgImg = image.cgImage(forProposedRect: &proposedRect, context: nil, hints: nil) else {
            return nil
        }
        let origW = CGFloat(cgImg.width)
        let origH = CGFloat(cgImg.height)
        guard origW > 2, origH > 2 else { return nil }

        let maxDim: CGFloat = 1600
        let scale = min(1.0, maxDim / max(origW, origH))
        let targetW = max(1, Int((origW * scale).rounded()))
        let targetH = max(1, Int((origH * scale).rounded()))

        guard let rep = NSBitmapImageRep(
            bitmapDataPlanes: nil,
            pixelsWide: targetW,
            pixelsHigh: targetH,
            bitsPerSample: 8,
            samplesPerPixel: 4,
            hasAlpha: true,
            isPlanar: false,
            colorSpaceName: .deviceRGB,
            bytesPerRow: 0,
            bitsPerPixel: 0
        ) else {
            return nil
        }
        NSGraphicsContext.saveGraphicsState()
        if let ctx = NSGraphicsContext(bitmapImageRep: rep) {
            NSGraphicsContext.current = ctx
            ctx.imageInterpolation = .high
            NSImage(cgImage: cgImg, size: NSSize(width: targetW, height: targetH))
                .draw(in: NSRect(x: 0, y: 0, width: targetW, height: targetH))
        }
        NSGraphicsContext.restoreGraphicsState()

        guard let pngData = rep.representation(using: .png, properties: [:]) else {
            return nil
        }
        let ts = Int(Date().timeIntervalSince1970)
        let shortId = String(UUID().uuidString.prefix(6)).lowercased()
        let outURL = uploadsDir(petHome: petHome).appendingPathComponent("\(prefix)_\(ts)_\(shortId).png")
        do {
            try pngData.write(to: outURL, options: .atomic)
            return outURL.path
        } catch {
            return nil
        }
    }

    /// Runs local Apple Neural Engine Vision OCR (`zh-Hans` + `en-US`) off the main thread for pasted images.
    static func runLocalVisionOCR(imagePaths: [String]) async -> String {
        guard !imagePaths.isEmpty else { return "" }
        return await Task.detached(priority: .userInitiated) {
            var blocks: [String] = []
            for (idx, path) in imagePaths.prefix(4).enumerated() {
                guard let img = NSImage(contentsOfFile: path) else { continue }
                var rect = NSRect(origin: .zero, size: img.size)
                guard let cg = img.cgImage(forProposedRect: &rect, context: nil, hints: nil) else { continue }
                let fname = URL(fileURLWithPath: path).lastPathComponent
                let ocr: String = await withCheckedContinuation { cont in
                    let req = VNRecognizeTextRequest { r, _ in
                        let obs = r.results as? [VNRecognizedTextObservation] ?? []
                        let lines = obs.compactMap { $0.topCandidates(1).first?.string }
                            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
                            .filter { !$0.isEmpty }
                        cont.resume(returning: lines.prefix(45).joined(separator: " | "))
                    }
                    req.recognitionLevel = .accurate
                    req.recognitionLanguages = ["zh-Hans", "en-US"]
                    req.usesLanguageCorrection = true
                    let handler = VNImageRequestHandler(cgImage: cg, options: [:])
                    do {
                        try handler.perform([req])
                    } catch {
                        cont.resume(returning: "")
                    }
                }
                if ocr.isEmpty {
                    blocks.append("[粘贴图片\(idx + 1): \(fname), \(cg.width)x\(cg.height), 路径: \(path)]（未识别到文字，偏向纯图像/照片/插画）")
                } else {
                    blocks.append("[粘贴图片\(idx + 1): \(fname), \(cg.width)x\(cg.height), 路径: \(path)] 端侧OCR文字：\(String(ocr.prefix(900)))")
                }
            }
            return blocks.joined(separator: "\n")
        }.value
    }
}

/// Compact pending pasted-image thumbnail strip shown above the floating input bar or chat reply bar.
struct PendingImageAttachmentStrip: View {
    let imagePaths: [String]
    var onRemove: (String) -> Void

    var body: some View {
        if !imagePaths.isEmpty {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(imagePaths, id: \.self) { path in
                        ZStack(alignment: .topTrailing) {
                            Button {
                                NSWorkspace.shared.open(URL(fileURLWithPath: path))
                            } label: {
                                if let img = NSImage(contentsOfFile: path) {
                                    Image(nsImage: img)
                                        .resizable()
                                        .interpolation(.high)
                                        .aspectRatio(contentMode: .fill)
                                        .frame(width: 52, height: 52)
                                        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                                } else {
                                    RoundedRectangle(cornerRadius: 10)
                                        .fill(Color.secondary.opacity(0.15))
                                        .frame(width: 52, height: 52)
                                }
                            }
                            .buttonStyle(.plain)
                            .overlay(
                                RoundedRectangle(cornerRadius: 10, style: .continuous)
                                    .stroke(Color.blue.opacity(0.45), lineWidth: 1)
                            )

                            Button {
                                onRemove(path)
                            } label: {
                                Image(systemName: "xmark.circle.fill")
                                    .font(.system(size: 13))
                                    .foregroundStyle(.white, Color.black.opacity(0.68))
                            }
                            .buttonStyle(.plain)
                            .offset(x: 4, y: -4)
                        }
                        .padding(.top, 4)
                        .padding(.trailing, 4)
                    }
                }
            }
        }
    }
}
