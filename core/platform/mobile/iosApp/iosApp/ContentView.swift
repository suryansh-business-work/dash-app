import ComposeApp
import SwiftUI
import UIKit

/// Hosts the shared Compose UI (`MainViewController` in composeApp/src/iosMain).
struct ComposeView: UIViewControllerRepresentable {
    func makeUIViewController(context: Context) -> UIViewController {
        MainViewControllerKt.MainViewController()
    }

    func updateUIViewController(_ uiViewController: UIViewController, context: Context) {}
}

struct ContentView: View {
    var body: some View {
        // The Compose screen handles safe areas and the keyboard itself (safeDrawingPadding).
        ComposeView()
            .ignoresSafeArea()
    }
}
