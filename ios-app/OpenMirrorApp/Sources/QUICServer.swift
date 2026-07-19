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
    private let frameRelay = FrameRelay()
    var onFingerprintReady: ((String) -> Void)?
    var onFrameReceived: ((Data, Bool) -> Void)?
    private var connectedRemotePublicKey: Data?
    private var sequenceNumber: UInt64 = 0
    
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
        parameters.includePeerToPeer = true
        
        listener = try NWListener(using: parameters, on: NWEndpoint.Port(rawValue: port)!)
        
        // Configure Bonjour on the main listener (no second listener needed)
        listener?.service = NWListener.Service(
            name: "OpenMirror iOS",
            type: "_openmirror._tcp"
        )
        
        listener?.newConnectionHandler = { [weak self] connection in
            self?.handleNewConnection(connection)
        }
        
        listener?.stateUpdateHandler = { [weak self] state in
            switch state {
            case .ready:
                print("QUIC Server listening on port \(self?.port ?? 0), Bonjour advertised")
            case .failed(let error):
                print("QUIC Server failed: \(error)")
            default:
                break
            }
        }
        
        listener?.start(queue: .global(qos: .userInitiated))
        
        // Start frame relay from broadcast extension
        frameRelay.onFrame = { [weak self] data, isKeyFrame in
            self?.sendEncryptedFrame(data, isKeyFrame: isKeyFrame)
        }
        frameRelay.start()
    }
    
    private func generateSelfSignedCertificate() -> SecIdentity? {
        let attributes: [String: Any] = [
            kSecAttrKeyType as String: kSecAttrKeyTypeRSA,
            kSecAttrKeySizeInBits as String: 2048
        ]
        
        var error: Unmanaged<CFError>?
        guard let privateKey = SecKeyCreateRandomKey(attributes as CFDictionary, &error) else {
            print("Failed to generate private key: \(error?.takeRetainedValue().localizedDescription ?? "unknown")")
            return nil
        }
        
        let publicKey = SecKeyCopyPublicKey(privateKey)!
        let publicKeyData = SecKeyCopyExternalRepresentation(publicKey, &error)! as Data
        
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
        let cn = "OpenMirror"
        let nameOid: [UInt8] = [0x06, 0x03, 0x55, 0x04, 0x03]
        let printableStringTag: [UInt8] = [0x13, UInt8(cn.count)] + cn.utf8
        let nameRdn: [UInt8] = nameOid + printableStringTag
        let nameSet: [UInt8] = [0x31, UInt8(nameRdn.count)] + nameRdn
        let nameSeq: [UInt8] = [0x30, UInt8(nameSet.count)] + nameSet
        let nameExplicit: [UInt8] = [0xa4, UInt8(nameSeq.count)] + nameSeq
        
        let validityFrom: [UInt8] = [0x17, 0x0d, 0x32, 0x34, 0x30, 0x31, 0x30, 0x31, 0x30, 0x30, 0x30, 0x30, 0x30, 0x30, 0x5a]
        let validityTo: [UInt8] = [0x17, 0x0d, 0x39, 0x39, 0x31, 0x32, 0x33, 0x31, 0x32, 0x33, 0x35, 0x39, 0x35, 0x39, 0x5a]
        let validity: [UInt8] = [0x30, UInt8(validityFrom.count + validityTo.count)] + validityFrom + validityTo
        
        let spki: [UInt8] = [0x03, UInt8(publicKey.count + 1), 0x00] + publicKey
        
        let version: [UInt8] = [0xa0, 0x03, 0x02, 0x01, 0x02]
        let serial: [UInt8] = [0x02, 0x01, 0x01]
        let sigAlg: [UInt8] = [0x30, 0x0d, 0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0b, 0x05, 0x00]
        let issuer = nameExplicit
        let subject = nameExplicit
        
        let sanDns: [UInt8] = [0x82, 0x09, 0x6f, 0x70, 0x65, 0x6e, 0x6d, 0x69, 0x72, 0x72, 0x6f, 0x72]
        let sanValue: [UInt8] = [0x30, UInt8(sanDns.count)] + sanDns
        let sanExt: [UInt8] = [0x30, UInt8(sanValue.count + 6), 0x06, 0x03, 0x55, 0x1d, 0x11, 0x04, UInt8(sanValue.count)] + sanValue
        let extensions: [UInt8] = [0xa3, UInt8(sanExt.count)] + sanExt
        
        let tbsCert: [UInt8] = version + serial + sigAlg + issuer + validity + subject + spki + extensions
        let tbsLen = encodeLength(tbsCert.count)
        let tbsWithHeader: [UInt8] = [0x30] + tbsLen + tbsCert
        
        let tbsData = Data(tbsWithHeader)
        var error: Unmanaged<CFError>?
        guard let signature = SecKeyCreateSignature(privateKey, .rsaSignatureMessagePKCS1v15SHA256, tbsData as CFData, &error) else {
            print("Failed to sign certificate: \(error?.takeRetainedValue().localizedDescription ?? "unknown")")
            return nil
        }
        let sigValue = [0x03, UInt8(signature.count + 1), 0x00] + (signature as Data)
        let sigAlgBlock = sigAlg
        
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
        frameRelay.stop()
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
        let publicKeyData = handshake.publicKey.rawRepresentation
        
        connection.send(content: publicKeyData, completion: .contentProcessed { [weak self] error in
            if let error = error {
                print("Handshake send error: \(error)")
                return
            }
            self?.receiveHandshakeResponse(on: connection)
        })
    }
    
    private func receiveHandshakeResponse(on connection: NWConnection) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 65536) { [weak self] data, _, isComplete, error in
            guard let self = self else { return }
            
            if let data = data, !data.isEmpty {
                do {
                    let sessionKey = try self.handshake.computeSharedSecret(remotePublicKey: data, isDesktopToDevice: false)
                    self.encryptionKey = sessionKey
                    self.connectedRemotePublicKey = data
                    print("Handshake completed, session key established")
                    
                    let localKey = self.handshake.publicKey.rawRepresentation
                    let fingerprint = EncryptionHandshake.computeFingerprint(localKey: localKey, remoteKey: data)
                    let sas = EncryptionHandshake.fingerprintToSAS(fingerprint)
                    self.onFingerprintReady?(sas)
                    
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
        guard let key = encryptionKey else {
            print("No session key, dropping \(data.count) bytes")
            return
        }
        
        // ponytail: iOS uses custom encrypted frame format, not bincode frame codec.
        // This differs from Rust QUIC transport which uses [4B LE len][bincode Frame].
        // Unification requires iOS to parse bincode frames — deferred to Year 2.
        // Frame format: [1B type][12B nonce][4B AAD length][N AAD][encrypted payload]
        guard data.count >= 17 else { return }
        
        let frameType = data[0]
        let nonce = data[1..<13]
        let aadLen = Int(data[13]) << 24 | Int(data[14]) << 16 | Int(data[15]) << 8 | Int(data[16])
        
        guard data.count >= 17 + aadLen else { return }
        let aad = data[17..<(17 + aadLen)]
        let ciphertext = data[(17 + aadLen)...]
        
        do {
            let sealedBox = try ChaChaPoly.SealedBox(nonce: ChaChaPoly.Nonce(data: nonce), ciphertext: ciphertext, tag: ciphertext.suffix(16))
            let plaintext = try ChaChaPoly.open(sealedBox, using: key)
            
            switch frameType {
            case 0x01: // Video frame
                let isKeyFrame = !aad.isEmpty && aad[0] == 0x01
                onFrameReceived?(plaintext, isKeyFrame)
            case 0x02: // Control event (from desktop)
                print("Control event received: \(plaintext.count) bytes")
            default:
                print("Unknown frame type: \(frameType)")
            }
        } catch {
            print("Decryption failed: \(error)")
        }
    }
    
    func sendEncryptedFrame(_ data: Data, isKeyFrame: Bool) {
        guard let key = encryptionKey else { return }
        
        sequenceNumber += 1
        let nonce = withUnsafeBytes(of: sequenceNumber.bigEndian) { Data($0) }
        // Pad nonce to 12 bytes (ChaChaPoly requires 12 bytes)
        let paddedNonce = Data(repeating: 0, count: 12 - nonce.count) + nonce
        
        let aad = Data([isKeyFrame ? 0x01 : 0x00])
        
        do {
            let sealedBox = try ChaChaPoly.seal(data, using: key, nonce: ChaChaPoly.Nonce(data: paddedNonce), authenticating: aad)
            
            // Frame: [1B type][12B nonce][4B AAD len][N AAD][ciphertext + tag]
            var frame = Data([0x01]) // video frame type
            frame.append(paddedNonce)
            var aadLen = UInt32(aad.count).bigEndian
            frame.append(Data(bytes: &aadLen, count: 4))
            frame.append(aad)
            frame.append(sealedBox.ciphertext)
            frame.append(sealedBox.tag)
            
            // Send to all connected desktops
            for conn in connections {
                sendFrame(frame, to: conn)
            }
        } catch {
            print("Encryption failed: \(error)")
        }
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
}
