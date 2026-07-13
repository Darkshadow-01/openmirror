import Foundation
import Network

/// Listens on App Group container socket for H.264 frames from the broadcast extension.
/// Relays frames to the desktop via the active NWConnection.
class FrameRelay {
    private var listener: NWListener?
    private var connection: NWConnection?
    private let queue = DispatchQueue(label: "com.openmirror.framerelay", qos: .userInitiated)
    var onFrame: ((Data, Bool) -> Void)?
    
    func start() {
        guard let containerURL = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: "group.com.openmirror.shared") else {
            print("[FrameRelay] Failed to get App Group container URL")
            return
        }
        
        let socketPath = containerURL.appendingPathComponent("broadcast_socket").path
        
        // Remove stale socket
        try? FileManager.default.removeItem(atPath: socketPath)
        
        guard let listener = try? NWListener(using: .tcp, on: NWEndpoint.UnixPath(socketPath)!) else {
            print("[FrameRelay] Failed to create listener on \(socketPath)")
            return
        }
        
        self.listener = listener
        
        listener.newConnectionHandler = { [weak self] conn in
            self?.handleConnection(conn)
        }
        
        listener.start(queue: queue)
        print("[FrameRelay] Listening on \(socketPath)")
    }
    
    func stop() {
        listener?.cancel()
        connection?.cancel()
        listener = nil
        connection = nil
        
        // Clean up socket file
        guard let containerURL = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: "group.com.openmirror.shared") else { return }
        let socketPath = containerURL.appendingPathComponent("broadcast_socket").path
        try? FileManager.default.removeItem(atPath: socketPath)
    }
    
    private func handleConnection(_ conn: NWConnection) {
        connection = conn
        conn.start(queue: queue)
        receiveFrame(on: conn)
    }
    
    private func receiveFrame(on conn: NWConnection) {
        // Read 5-byte header: [1B keyframe][4B big-endian length]
        conn.receive(minimumIncompleteLength: 5, maximumLength: 5) { [weak self] headerData, _, isComplete, error in
            guard let self = self else { return }
            
            if let error = error {
                print("[FrameRelay] Header receive error: \(error)")
                return
            }
            
            guard let headerData = headerData, headerData.count == 5 else {
                if isComplete { return }
                self.receiveFrame(on: conn)
                return
            }
            
            let isKeyFrame = headerData[0] == 0x01
            let payloadLength = Int(headerData[1]) << 24 | Int(headerData[2]) << 16 | Int(headerData[3]) << 8 | Int(headerData[4])
            
            guard payloadLength > 0 && payloadLength < 10_000_000 else {
                print("[FrameRelay] Invalid payload length: \(payloadLength)")
                self.receiveFrame(on: conn)
                return
            }
            
            // Read payload
            conn.receive(minimumIncompleteLength: payloadLength, maximumLength: payloadLength) { [weak self] payloadData, _, _, _ in
                guard let self = self, let payloadData = payloadData else { return }
                
                self.onFrame?(payloadData, isKeyFrame)
                self.receiveFrame(on: conn)
            }
        }
    }
}
