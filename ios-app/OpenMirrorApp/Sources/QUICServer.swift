import Foundation
import Network

class QUICServer {
    private var listener: NWListener?
    private let port: UInt16 = 7200
    private var connections: [NWConnection] = []
    private let encryptionKey: SymmetricKey?
    
    init(encryptionKey: SymmetricKey? = nil) {
        self.encryptionKey = encryptionKey
    }
    
    func start() throws {
        let parameters = NWParameters()
        parameters.defaultProtocolStack.mirrorProtocolOptions!.createEndpoint = true
        
        let descriptor = NWProtocolTCP.Options()
        descriptor.enableKeepalive = true
        descriptor.keepaliveIdle = 30
        parameters.defaultProtocolStack.applicationProtocolOptions.insert(descriptor, at: 0)
        
        listener = try NWListener(using: parameters, on: NWEndpoint.Port(rawValue: port)!)
        
        listener?.newConnectionHandler = { [weak self] connection in
            self?.handleNewConnection(connection)
        }
        
        listener?.stateUpdateHandler = { state in
            switch state {
            case .ready:
                print("QUIC Server listening on port \(self.port)")
            case .failed(let error):
                print("QUIC Server failed: \(error)")
            default:
                break
            }
        }
        
        listener?.start(queue: .global(qos: .userInitiated))
        startBonjour()
    }
    
    func stop() {
        listener?.cancel()
        connections.forEach { $0.cancel() }
        connections.removeAll()
    }
    
    private func handleNewConnection(_ connection: NWConnection) {
        connections.append(connection)
        
        connection.stateUpdateHandler = { [weak self] state in
            switch state {
            case .ready:
                print("New connection established")
                self?.receiveData(on: connection)
            case .failed(let error):
                print("Connection failed: \(error)")
                self?.removeConnection(connection)
            case .cancelled:
                self?.removeConnection(connection)
            default:
                break
            }
        }
        
        connection.start(queue: .global(qos: .userInitiated))
    }
    
    private func receiveData(on connection: NWConnection) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 65536) { [weak self] data, _, isComplete, error in
            if let data = data, !data.isEmpty {
                self?.processReceivedData(data, on: connection)
            }
            
            if isComplete || error != nil {
                self?.removeConnection(connection)
            } else {
                self?.receiveData(on: connection)
            }
        }
    }
    
    private func processReceivedData(_ data: Data, on connection: NWConnection) {
        // Process handshake or control messages
        print("Received \(data.count) bytes")
    }
    
    func sendFrame(_ data: Data, to connection: NWConnection) {
        connection.send(content: data, completion: .contentProcessed { error in
            if let error = error {
                print("Send error: \(error)")
            }
        })
    }
    
    private func removeConnection(_ connection: NWConnection) {
        connections.removeAll { $0 === connection }
    }
    
    private func startBonjour() {
        let parameters = NWParameters()
        parameters.includePeerToPeer = true
        
        let bonjourService = NWListener.Service(
            name: "OpenMirror iOS",
            type: "_openmirror._tcp",
            txtRecord: NWTXTRecord(["caps": "ios-ro"])
        )
        
        do {
            let bonjourListener = try NWListener(using: parameters)
            bonjourListener.service = bonjourService
            
            bonjourListener.newConnectionHandler = { [weak self] connection in
                self?.handleNewConnection(connection)
            }
            
            bonjourListener.start(queue: .global(qos: .userInitiated))
            print("Bonjour service advertised: _openmirror._tcp")
        } catch {
            print("Failed to start Bonjour: \(error)")
        }
    }
}
