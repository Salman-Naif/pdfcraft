import OSLog
import UIKit
import WebKit

let logger = Logger(subsystem: "ai.storyteller.pdfcraft", category: "app")

/// Files in and out of the page. The messages are described in crates/ui-egui/src/native_host.rs.
/// Serves the app itself from the bundle's `web` folder, and documents the user opens from
/// `incoming/`; files the page sends are collected on disk, then saved or printed.
final class FileBridge: NSObject {
    static let scheme = "pdfcraft"
    static let home = URL(string: "pdfcraft://app/index.html")!

    weak var presenter: UIViewController?
    var runScript: ((String) -> Void)?

    /// A file on its way out of the page.
    private final class Outgoing {
        let id: Int
        let name: String
        let print: Bool
        let folder: URL
        var file: URL { folder.appendingPathComponent(name) }
        var handle: FileHandle?
        var error: String?

        init(id: Int, name: String, print: Bool, folder: URL) {
            self.id = id
            self.name = name
            self.print = print
            self.folder = folder
        }
    }

    /// All writing, in order.
    private let io = DispatchQueue(label: "ai.storyteller.pdfcraft.files")
    private let incoming: URL
    private let outgoing: URL

    // Used only on `io`.
    private var receiving: [Int: Outgoing] = [:]

    // Used only on the main thread.
    private var beforeReady: [[String: Any]] = []
    private var toPresent: [Outgoing] = []
    private var presented: Outgoing?
    private var ready = false

    override init() {
        let base = FileManager.default.temporaryDirectory
        incoming = base.appendingPathComponent("incoming", isDirectory: true)
        outgoing = base.appendingPathComponent("outgoing", isDirectory: true)
        super.init()
        for folder in [incoming, outgoing] {
            try? FileManager.default.removeItem(at: folder)
            try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        }
    }

    /// The page died: a new one will say when it is ready.
    func pageGone() {
        ready = false
        toPresent.removeAll()
    }

    // MARK: Into the page

    func open(_ url: URL) {
        io.async { [self] in
            let id = UUID().uuidString
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            var copied: Error?
            var coordination: NSError?
            NSFileCoordinator().coordinate(readingItemAt: url, error: &coordination) { readable in
                do {
                    try FileManager.default.copyItem(at: readable, to: incoming.appendingPathComponent(id))
                } catch {
                    copied = error
                }
            }
            let failure = coordination ?? copied
            DispatchQueue.main.async { [self] in
                if let failure {
                    return alert(failure.localizedDescription)
                }
                let message: [String: Any] = ["type": "open", "url": "incoming/\(id)", "name": url.lastPathComponent]
                if ready {
                    tell(message)
                } else {
                    beforeReady.append(message)
                }
            }
        }
    }

    // MARK: Out of the page

    func receive(_ text: String) {
        guard let message = (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [String: Any],
            let type = message["type"] as? String
        else { return }
        if type == "ready" {
            ready = true
            logger.notice("page ready")
            beforeReady.forEach(tell)
            beforeReady.removeAll()
            return
        }
        guard let id = message["id"] as? Int else { return }
        io.async { [self] in
            switch type {
            case "begin": begin(id, message)
            case "chunk": chunk(id, message["data"] as? String ?? "")
            case "end": end(id)
            default: break
            }
        }
    }

    private func begin(_ id: Int, _ message: [String: Any]) {
        let file = Outgoing(
            id: id, name: Self.fileName(message["name"] as? String), print: message["kind"] as? String == "print",
            folder: outgoing.appendingPathComponent(UUID().uuidString, isDirectory: true))
        receiving[id] = file
        do {
            try FileManager.default.createDirectory(at: file.folder, withIntermediateDirectories: true)
            try Data().write(to: file.file)
            file.handle = try FileHandle(forWritingTo: file.file)
        } catch {
            file.error = error.localizedDescription
        }
    }

    private func chunk(_ id: Int, _ data: String) {
        guard let file = receiving[id], file.error == nil else { return }
        do {
            guard let bytes = Data(base64Encoded: data) else { throw CocoaError(.fileReadCorruptFile) }
            try file.handle?.write(contentsOf: bytes)
        } catch {
            file.error = error.localizedDescription
        }
    }

    private func end(_ id: Int) {
        guard let file = receiving.removeValue(forKey: id) else { return }
        do {
            try file.handle?.close()
        } catch {
            file.error = file.error ?? error.localizedDescription
        }
        DispatchQueue.main.async { [self] in
            if let error = file.error {
                finish(file, "failed", error)
            } else {
                toPresent.append(file)
                presentNext()
            }
        }
    }

    /// One save or print screen at a time.
    private func presentNext() {
        guard presented == nil, !toPresent.isEmpty else { return }
        let file = toPresent.removeFirst()
        guard let presenter else { return finish(file, "failed", "no window") }
        presented = file
        if file.print {
            let printing = UIPrintInteractionController.shared
            let info = UIPrintInfo(dictionary: nil)
            info.jobName = file.name
            printing.printInfo = info
            printing.printingItem = file.file
            let done: UIPrintInteractionController.CompletionHandler = { [weak self] _, completed, error in
                self?.dismissed(error != nil ? "failed" : completed ? "saved" : "cancelled", error?.localizedDescription)
            }
            let view = presenter.view!
            let shown =
                presenter.traitCollection.userInterfaceIdiom == .pad
                ? printing.present(from: CGRect(x: view.bounds.midX, y: view.bounds.midY, width: 1, height: 1), in: view, animated: true, completionHandler: done)
                : printing.present(animated: true, completionHandler: done)
            if !shown {
                dismissed("failed", "printing is not available")
            }
        } else {
            let picker = UIDocumentPickerViewController(forExporting: [file.file], asCopy: true)
            picker.delegate = self
            // A swipe would close a sheet without calling the delegate on some versions.
            picker.isModalInPresentation = true
            presenter.present(picker, animated: true)
        }
    }

    private func dismissed(_ status: String, _ error: String? = nil) {
        guard let file = presented else { return }
        presented = nil
        finish(file, status, error)
        presentNext()
    }

    private func finish(_ file: Outgoing, _ status: String, _ error: String? = nil) {
        io.async { try? FileManager.default.removeItem(at: file.folder) }
        var message: [String: Any] = ["type": "result", "id": file.id, "status": status]
        message["error"] = error
        tell(message)
    }

    private func tell(_ message: [String: Any]) {
        // The detail is JSON inside a JavaScript string: encoded twice, as a one-element array.
        guard let json = try? JSONSerialization.data(withJSONObject: message),
            let text = String(data: json, encoding: .utf8),
            let quoted = try? JSONSerialization.data(withJSONObject: [text]),
            let array = String(data: quoted, encoding: .utf8)
        else { return }
        runScript?("window.dispatchEvent(new CustomEvent('pdfcraft-native',{detail:\(array)[0]}))")
    }

    private func alert(_ text: String) {
        let alert = UIAlertController(title: nil, message: text, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "OK", style: .default))
        presenter?.present(alert, animated: true)
    }

    /// A document's name as a file name: no folders, not hidden, not too long.
    private static func fileName(_ name: String?) -> String {
        let clean = (name ?? "").components(separatedBy: CharacterSet(charactersIn: "/\\:\0").union(.newlines)).joined(separator: "-")
        let trimmed = clean.trimmingCharacters(in: CharacterSet(charactersIn: ". "))
        guard !trimmed.isEmpty else { return "document.pdf" }
        let ext = (trimmed as NSString).pathExtension
        var stem = (trimmed as NSString).deletingPathExtension
        while stem.utf8.count > 200 { stem.removeLast() }
        return ext.isEmpty ? stem : "\(stem).\(ext.prefix(20))"
    }
}

extension FileBridge: UIDocumentPickerDelegate {
    func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        dismissed(urls.isEmpty ? "cancelled" : "saved")
    }

    func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
        dismissed("cancelled")
    }
}

extension FileBridge: WKURLSchemeHandler {
    private static let types = [
        "html": "text/html", "js": "text/javascript", "wasm": "application/wasm", "css": "text/css", "txt": "text/plain",
    ]

    func webView(_ webView: WKWebView, start task: WKURLSchemeTask) {
        guard let url = task.request.url, let (file, type) = resolve(url), let data = try? Data(contentsOf: file, options: .mappedIfSafe),
            let response = HTTPURLResponse(
                url: url, statusCode: 200, httpVersion: "HTTP/1.1",
                headerFields: ["Content-Type": type, "Content-Length": String(data.count), "Cache-Control": "no-store"])
        else {
            return task.didFailWithError(URLError(.fileDoesNotExist))
        }
        task.didReceive(response)
        task.didReceive(data)
        task.didFinish()
    }

    /// Requests are answered before `start` returns, so there is never one to stop.
    func webView(_ webView: WKWebView, stop task: WKURLSchemeTask) {}

    private func resolve(_ url: URL) -> (URL, String)? {
        let parts = url.path.split(separator: "/").map(String.init)
        if parts.count == 2, parts[0] == "incoming", let id = UUID(uuidString: parts[1]) {
            logger.notice("served incoming file")
            return (incoming.appendingPathComponent(id.uuidString), "application/pdf")
        }
        guard !parts.isEmpty, !parts.contains(".."), let site = Bundle.main.url(forResource: "web", withExtension: nil) else { return nil }
        let file = parts.reduce(site) { $0.appendingPathComponent($1) }
        return (file, Self.types[file.pathExtension] ?? "application/octet-stream")
    }
}
