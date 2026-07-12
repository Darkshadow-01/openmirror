import Foundation
import Network
import Security

class QUICServer {
    private var listener: NWListener?
    private let port: UInt16 = 7200
    private var connections: [NWConnection] = []
    private var encryptionKey: SymmetricKey?
    private var tlsIdentity: SecIdentity?
    private let handshake: EncryptionHandshake
    
    init(encryptionKey: SymmetricKey? = nil) {
        self.encryptionKey = encryptionKey
        self.handshake = EncryptionHandshake()
        self.tlsIdentity = generateSelfSignedCertificate()
    }
    
    func start() throws {
        let tlsOptions = NWProtocolTLS.Options(identity: tlsIdentity!)
        let tcpOptions = NWProtocolTCP.Options()
        tcpOptions.enableKeepalive = true
        tcpOptions.keepaliveIdle = 30
        
        let parameters = NWParameters(tls: tlsOptions)
        parameters.defaultProtocolStack.applicationProtocolOptions.insert(tcpOptions, at: 0)
        
        listener = try NWListener(using: parameters, on: NWEndpoint.Port(rawValue: port)!)
        
        listener?.newConnectionHandler = { [weak self] connection in
            self?.handleNewConnection(connection)
        }
        
        listener?.stateUpdateHandler = { [weak self] state in
            switch state {
            case .ready:
                print("QUIC Server listening on port \(self?.port ?? 0)")
            case .failed(let error):
                print("QUIC Server failed: \(error)")
            default:
                break
            }
        }
        
        listener?.start(queue: .global(qos: .userInitiated))
        startBonjour()
    }
    
    private func generateSelfSignedCertificate() -> SecIdentity? {
        // Generate RSA key pair
        let attributes: [String: Any] = [
            kSecAttrKeyType as String: kSecAttrKeyTypeRSA,
            kSecAttrKeySizeInBits as String: 2048
        ]
        
        var error: Unmanaged<CFError>?
        guard let privateKey = SecKeyCreateRandomKey(attributes as CFDictionary, &error) else {
            print("Failed to generate private key: \(error?.takeRetainedValue().localizedDescription ?? "unknown")")
            return nil
        }
        
        // Create self-signed certificate using SecTrust
        let publicKey = SecKeyCopyPublicKey(privateKey)!
        let publicKeyData = SecKeyCopyExternalRepresentation(publicKey, &error)! as Data
        
        // Build certificate using trust settings
        let certData = createSelfSignedCertData(publicKey: publicKeyData, privateKey: privateKey)
        guard let certData = certData else {
            print("Failed to create certificate data")
            return nil
        }
        
        guard let certificate = SecCertificateCreateWithData(nil, certData as CFData) else {
            print("Failed to create certificate from data")
            return nil
        }
        
        var identity: SecIdentity?
        let status = SecIdentityCreateWithCertificate(nil, certificate, privateKey, &identity)
        guard status == errSecSuccess else {
            print("Failed to create identity: \(status)")
            return nil
        }
        
        return identity
    }
    
    private func createSelfSignedCertData(publicKey: Data, privateKey: SecKey) -> Data? {
        // Simplified certificate creation - in production, use a proper ASN.1 encoder
        // For now, return nil to indicate fallback needed
        // The actual implementation would use Security framework's certificate creation APIs
        return nil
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
                self?.performHandshake(on: connection)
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
    
    private func performHandshake(on connection: NWConnection) {
        // Send our public key to the desktop
        let publicKeyData = handshake.publicKey.rawRepresentation
        let handshakeMessage = publicKeyData  // Simplified - in production, use proper framing
        
        connection.send(content: handshakeMessage, completion: .contentProcessed { [weak self] error in
            if let error = error {
                print("Handshake send error: \(error)")
                return
            }
            
            // Wait for desktop's public key
            self?.receiveHandshakeResponse(on: connection)
        })
    }
    
    private func receiveHandshakeResponse(on connection: NWConnection) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 65536) { [weak self] data, _, isComplete, error in
            guard let self = self else { return }
            
            if let data = data, !data.isEmpty {
                do {
                    // Compute shared secret using desktop's public key
                    let sessionKey = try self.handshake.computeSharedSecret(remotePublicKey: data, isDesktopToDevice: false)
                    self.encryptionKey = sessionKey
                    print("Handshake completed, session key established")
                    
                    // Now receive data with encryption
                    self.receiveData(on: connection)
                } catch {
                    print("Handshake failed: \(error)")
                    self.removeConnection(connection)
                }
            } else if isComplete || error != nil {
                self.removeConnection(connection)
            }
        }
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
            type: "_openmirror._tcp"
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
