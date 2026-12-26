import UIKit
import WebKit

/// Shows the PdfCraft web build, served from the app bundle, and gives it files, saving,
/// printing and links.
final class WebViewController: UIViewController {
    let files = FileBridge()
    private var webView: WKWebView?
    private static let chrome = UIColor { traits in
        traits.userInterfaceStyle == .dark
            ? UIColor(red: 0x19 / 255, green: 0x19 / 255, blue: 0x1C / 255, alpha: 1)
            : UIColor(red: 0xF1 / 255, green: 0xF1 / 255, blue: 0xF3 / 255, alpha: 1)
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = Self.chrome
        files.presenter = self
        files.runScript = { [weak self] script in self?.webView?.evaluateJavaScript(script) }

        let configuration = WKWebViewConfiguration()
        configuration.setURLSchemeHandler(files, forURLScheme: FileBridge.scheme)
        // Links open from the page's next frame, not from the tap itself.
        configuration.preferences.javaScriptCanOpenWindowsAutomatically = true
        configuration.userContentController.add(MessageRelay(files), name: "pdfcraftNative")

        let web = WKWebView(frame: view.bounds, configuration: configuration)
        web.navigationDelegate = self
        web.uiDelegate = self
        web.isOpaque = false
        web.backgroundColor = Self.chrome
        // The page fills the view and scrolls documents itself.
        web.scrollView.isScrollEnabled = false
        web.scrollView.bounces = false
        web.scrollView.contentInsetAdjustmentBehavior = .never
        #if DEBUG
        if #available(iOS 16.4, *) { web.isInspectable = true }
        #endif
        web.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(web)
        let safe = view.safeAreaLayoutGuide
        // The keyboard guide's top is the bottom safe area while the keyboard is hidden.
        NSLayoutConstraint.activate([
            web.topAnchor.constraint(equalTo: safe.topAnchor),
            web.leadingAnchor.constraint(equalTo: safe.leadingAnchor),
            web.trailingAnchor.constraint(equalTo: safe.trailingAnchor),
            web.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor),
        ])
        webView = web
        web.load(URLRequest(url: FileBridge.home))
    }
}

extension WebViewController: WKNavigationDelegate, WKUIDelegate {
    func webView(
        _ webView: WKWebView, decidePolicyFor action: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
    ) {
        guard let url = action.request.url, action.targetFrame?.isMainFrame != false else { return decisionHandler(.allow) }
        if url.scheme == FileBridge.scheme {
            return decisionHandler(.allow)
        }
        // The app is one page: every other address is a link the user followed.
        openLink(url)
        decisionHandler(.cancel)
    }

    func webView(
        _ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for action: WKNavigationAction, windowFeatures: WKWindowFeatures
    ) -> WKWebView? {
        // Reached only if a new window's address wasn't already sent to openLink above.
        return nil
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        logger.error("web content process gone")
        files.pageGone()
        webView.load(URLRequest(url: FileBridge.home))
        let alert = UIAlertController(title: nil, message: NSLocalizedString("renderer_gone", comment: ""), preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "OK", style: .default))
        present(alert, animated: true)
    }

    private func openLink(_ url: URL) {
        guard let scheme = url.scheme, ["https", "http", "mailto"].contains(scheme) else { return }
        UIApplication.shared.open(url)
    }
}

/// `WKUserContentController` keeps its handlers alive; this breaks the cycle.
private final class MessageRelay: NSObject, WKScriptMessageHandler {
    private weak var target: FileBridge?

    init(_ target: FileBridge) {
        self.target = target
    }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        guard message.frameInfo.isMainFrame, let text = message.body as? String else { return }
        target?.receive(text)
    }
}
