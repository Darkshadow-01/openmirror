import Foundation
import SwiftUI

class ConnectionState: ObservableObject {
    @Published var isConnected = false
    @Published var fingerprint: String = ""
    @Published var encryptionKey: SymmetricKey?
    
    private let quicServer: QUICServer
    
    init() {
        self.quicServer = QUICServer()
        self.quicServer.onFingerprintReady = { [weak self] sas in
            DispatchQueue.main.async {
                self?.fingerprint = sas
                self?.isConnected = true
            }
        }
    }
    
    func start() {
        do {
            try quicServer.start()
        } catch {
            print("Failed to start QUIC server: \(error)")
        }
    }
    
    func stop() {
        quicServer.stop()
        DispatchQueue.main.async {
            self.isConnected = false
            self.fingerprint = ""
        }
    }
}
