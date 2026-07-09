import SwiftUI

struct StatusView: View {
    @State private var isConnected = false
    @State private var fingerprint: String = ""
    @State private var bytesSent: UInt64 = 0
    @State private var connectionType: String = "WiFi"
    
    var body: some View {
        NavigationView {
            List {
                Section("Connection") {
                    HStack {
                        Text("Status")
                        Spacer()
                        HStack {
                            Circle()
                                .fill(isConnected ? Color.green : Color.red)
                                .frame(width: 8, height: 8)
                            Text(isConnected ? "Connected" : "Disconnected")
                        }
                    }
                    
                    HStack {
                        Text("Type")
                        Spacer()
                        Text(connectionType)
                    }
                }
                
                Section("Security") {
                    HStack {
                        Text("Fingerprint")
                        Spacer()
                        Text(fingerprint.isEmpty ? "Not connected" : fingerprint)
                            .font(.caption)
                            .foregroundColor(.secondary)
                    }
                    
                    HStack {
                        Text("Encryption")
                        Spacer()
                        Text("ChaCha20-Poly1305")
                            .foregroundColor(.green)
                    }
                }
                
                Section("Statistics") {
                    HStack {
                        Text("Bytes Sent")
                        Spacer()
                        Text(ByteCountFormatter.string(fromByteCount: Int64(bytesSent), countStyle: .file))
                    }
                }
                
                Section {
                    Button("Disconnect") {
                        disconnect()
                    }
                    .foregroundColor(.red)
                }
            }
            .navigationTitle("OpenMirror")
        }
    }
    
    private func disconnect() {
        isConnected = false
        bytesSent = 0
        fingerprint = ""
    }
}

#Preview {
    StatusView()
}
