import ComposeApp
import SwiftUI

@main
struct iOSApp: App {
    var body: some Scene {
        WindowGroup {
            ContentView()
                // Links of the app's own scheme and of the business's address (Info.plist, Links.entitlements).
                .onOpenURL { url in MainViewControllerKt.linkOpened(url: url.absoluteString) }
        }
    }
}
