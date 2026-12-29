import SwiftUI

@main
struct OpenMirrorApp: App {
    var body: some Scene {
        WindowGroup {
            ContentView()
        }
    }
}

struct ContentView: View {
    @State private var statusText = "Ready to mirror"
    @State private var developerControlEnabled = true

    var body: some View {
        NavigationStack {
            VStack(spacing: 16) {
                Image(systemName: "iphone.radiowaves.left.and.right")
                    .font(.system(size: 44))
                    .foregroundStyle(.blue)

                Text("OpenMirror")
                    .font(.title2.bold())

                Text(statusText)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)

                Toggle("Developer Mode Control (WDA)", isOn: $developerControlEnabled)
                    .padding()
                    .background(.thinMaterial, in: RoundedRectangle(cornerRadius: 12))

                Text("Start broadcasting from Control Center → Screen Recording → OpenMirror. Encryption uses X25519 + ChaCha20-Poly1305.")
                    .font(.footnote)
                    .multilineTextAlignment(.center)
                    .foregroundStyle(.secondary)
                    .padding(.horizontal)
            }
            .padding()
            .navigationTitle("Mirroring")
        }
    }
}
