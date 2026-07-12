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
    var onFingerprintReady: ((String) -> Void)?
    private var connectedRemotePublicKey: Data?
    
    init(encryptionKey: SymmetricKey? = nil) {
        self.encryptionKey = encryptionKey
        self.handshake = EncryptionHandshake()
        self.tlsIdentity = generateSelfSignedCertificate()
    }
    
    func start() throws {
        guard let identity = tlsIdentity else {
            throw NSError(domain: "QUICServer", code: 1, userInfo: [NSLocalizedDescriptionKey: "Failed to generate self-signed certificate"])
        }
        let tlsOptions = NWProtocolTLS.Options(identity: identity)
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
        // Build a minimal X.509 v3 self-signed certificate (DER-encoded)
        // Subject and Issuer: CN=OpenMirror
        let cn = "OpenMirror"
        let cnData = [0x0c, UInt8(cn.count)] + cn.utf8
        
        // Name: SEQUENCE { SET { SEQUENCE { OID 2.5.4.3, PrintableString CN } } }
        let nameOid: [UInt8] = [0x06, 0x03, 0x55, 0x04, 0x03] // OID 2.5.4.3
        let printableStringTag: [UInt8] = [0x13, UInt8(cn.count)] + cn.utf8
        let nameRdn: [UInt8] = nameOid + printableStringTag
        let nameSet: [UInt8] = [0x31, UInt8(nameRdn.count)] + nameRdn
        let nameSeq: [UInt8] = [0x30, UInt8(nameSet.count)] + nameSet
        let nameExplicit: [UInt8] = [0xa4, UInt8(nameSeq.count)] + nameSeq
        
        // Validity: 2024-01-01 to 2099-12-31 (UTC)
        let validityFrom: [UInt8] = [0x17, 0x0d, 0x32, 0x34, 0x30, 0x31, 0x30, 0x31, 0x30, 0x30, 0x30, 0x30, 0x30, 0x30, 0x5a]
        let validityTo: [UInt8] = [0x17, 0x0d, 0x39, 0x39, 0x31, 0x32, 0x33, 0x31, 0x32, 0x33, 0x35, 0x39, 0x35, 0x39, 0x5a]
        let validity: [UInt8] = [0x30, UInt8(validityFrom.count + validityTo.count)] + validityFrom + validityTo
        
        // SubjectPublicKeyInfo: just use the raw public key data wrapped in SEQUENCE
        let spki: [UInt8] = [0x03, UInt8(publicKey.count + 1), 0x00] + publicKey
        
        // TBSCertificate: version[0] + serialNumber[1] + signature[2] + issuer[3] + validity[4] + subject[5] + spki[6] + extensions[7]
        let version: [UInt8] = [0xa0, 0x03, 0x02, 0x01, 0x02] // v3
        let serial: [UInt8] = [0x02, 0x01, 0x01] // serial = 1
        let sigAlg: [UInt8] = [0x30, 0x0d, 0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0b, 0x05, 0x00] // SHA256WithRSA
        let issuer = nameExplicit // self-signed, issuer = subject
        let subject = nameExplicit
        
        // Subject Alternative Name extension (OID 2.5.29.17)
        let sanDns: [UInt8] = [0x82, 0x09, 0x6f, 0x70, 0x65, 0x6e, 0x6d, 0x69, 0x72, 0x72, 0x6f, 0x72] // DNS:openmirror
        let sanValue: [UInt8] = [0x30, UInt8(sanDns.count)] + sanDns
        let sanExt: [UInt8] = [0x30, UInt8(sanValue.count + 6), 0x06, 0x03, 0x55, 0x1d, 0x11, 0x04, UInt8(sanValue.count)] + sanValue
        let extensions: [UInt8] = [0xa3, UInt8(sanExt.count)] + sanExt
        
        let tbsCert: [UInt8] = version + serial + sigAlg + issuer + validity + subject + spki + extensions
        let tbsLen = encodeLength(tbsCert.count)
        let tbsWithHeader: [UInt8] = [0x30] + tbsLen + tbsCert
        
        // Sign the TBSCertificate
        let tbsData = Data(tbsWithHeader)
        guard let signature = SecKeyCreateSignature(privateKey, .rsaSignatureMessagePKCS1v15SHA256, tbsData as CFData, &error) else {
            print("Failed to sign certificate: \(error?.takeRetainedValue().localizedDescription ?? "unknown")")
            return nil
        }
        let sigValue = [0x03, UInt8(signature.count + 1), 0x00] + (signature as Data)
        let sigAlgBlock = sigAlg
        
        // Final Certificate = SEQUENCE { TBSCertificate, SignatureAlgorithm, BIT STRING }
        let certBody = tbsCert + sigAlgBlock + sigValue
        let certLen = encodeLength(certBody.count)
        return ([0x30] + certLen + certBody) as Data
    }
    
    private func encodeLength(_ length: Int) -> [UInt8] {
        if length < 0x80 {
            return [UInt8(length)]
        } else if length < 0x100 {
            return [0x81, UInt8(length)]
        } else {
            return [0x82, UInt8(length >> 8), UInt8(length & 0xff)]
        }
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
                    self.connectedRemotePublicKey = data
                    print("Handshake completed, session key established")
                    
                    // Compute and emit fingerprint
                    let localKey = self.handshake.publicKey.rawRepresentation
                    let fingerprint = EncryptionHandshake.computeFingerprint(localKey: localKey, remoteKey: data)
                    let sas = EncryptionHandshake.fingerprintToSAS(fingerprint)
                    self.onFingerprintReady?(sas)
                    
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
