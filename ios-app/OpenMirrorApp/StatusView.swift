import SwiftUI

struct StatusView: View {
    @EnvironmentObject var connectionState: ConnectionState
    @State private var bytesSent: UInt64 = 0
    @State private var connectionType: String = "WiFi"
    @State private var showHelp = false
    
    var body: some View {
        NavigationView {
            List {
                Section("Connection") {
                    HStack {
                        Text("Status")
                        Spacer()
                        HStack {
                            Circle()
                                .fill(connectionState.isConnected ? Color.green : Color.red)
                                .frame(width: 8, height: 8)
                            Text(connectionState.isConnected ? "Connected" : "Disconnected")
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
                        Text(connectionState.fingerprint.isEmpty ? "Not connected" : connectionState.fingerprint)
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
                    Button("How to Start") {
                        showHelp = true
                    }
                    
                    Button("Disconnect") {
                        disconnect()
                    }
                    .foregroundColor(.red)
                }
            }
            .navigationTitle("OpenMirror")
            .sheet(isPresented: $showHelp) {
                HelpDrawer(isPresented: $showHelp)
            }
        }
    }
    
    private func disconnect() {
        connectionState.stop()
        bytesSent = 0
    }
}

struct HelpDrawer: View {
    @Binding var isPresented: Bool
    
    var body: some View {
        NavigationView {
            List {
                Section("Getting Started") {
                    StepRow(number: 1, title: "Enable Screen Recording", description: "Go to Settings > Control Center > Customize Controls. Add Screen Recording.")
                    StepRow(number: 2, title: "Start Mirroring", description: "Open Control Center, long-press Screen Recording, select OpenMirror.")
                    StepRow(number: 3, title: "Connect Desktop", description: "Open OpenMirror on your desktop. Your iOS device will appear automatically.")
                    StepRow(number: 4, title: "Verify Fingerprint", description: "Compare the 6-word fingerprint on both devices to ensure secure connection.")
                }
                
                Section("Troubleshooting") {
                    Text("If your device doesn't appear, ensure both devices are on the same WiFi network.")
                    Text("For USB connection, connect via Lightning/USB-C cable and trust the computer.")
                }
                
                Section {
                    Button("Done") {
                        isPresented = false
                    }
                }
            }
            .navigationTitle("How to Start")
        }
    }
}

struct StepRow: View {
    let number: Int
    let title: String
    let description: String
    
    var body: some View {
        HStack(alignment: .top) {
            Text("\(number)")
                .font(.title2)
                .fontWeight(.bold)
                .foregroundColor(.blue)
                .frame(width: 30)
            
            VStack(alignment: .leading) {
                Text(title)
                    .font(.headline)
                Text(description)
                    .font(.subheadline)
                    .foregroundColor(.secondary)
            }
        }
    }
}

#Preview {
    StatusView()
}
