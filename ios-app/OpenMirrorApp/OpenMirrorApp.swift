import SwiftUI

@main
struct OpenMirrorApp: App {
    @StateObject private var connectionState = ConnectionState()
    
    var body: some Scene {
        WindowGroup {
            ContentView()
                .environmentObject(connectionState)
                .onAppear {
                    connectionState.start()
                }
        }
    }
}
