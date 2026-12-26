import UIKit

@main
final class AppDelegate: UIResponder, UIApplicationDelegate {}

final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private let web = WebViewController()

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        window.rootViewController = web
        window.makeKeyAndVisible()
        self.window = window
        open(options.urlContexts)
        #if DEBUG
        // mobile/smoke-ios.sh: a simulator has no command that opens a document in an app.
        if let path = UserDefaults.standard.string(forKey: "openFile") {
            web.files.open(URL(fileURLWithPath: path))
        }
        #endif
    }

    func scene(_ scene: UIScene, openURLContexts contexts: Set<UIOpenURLContext>) {
        open(contexts)
    }

    /// Files from Share ▸ Open in PdfCraft and from the Files app.
    private func open(_ contexts: Set<UIOpenURLContext>) {
        for context in contexts where context.url.isFileURL {
            web.files.open(context.url)
        }
    }
}
