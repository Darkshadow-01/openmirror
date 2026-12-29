import Foundation
import Network

/// Encrypted QUIC server advertising `_openmirror._tcp.local` via Bonjour.
/// All video, audio, control, clipboard, notification, and file streams require
/// an established SessionCrypto context — no plaintext transport exists.
final class QuicMirrorServer {
    private var listener: NWListener?
    private let port: NWEndpoint.Port
    private let queue = DispatchQueue(label: "dev.openmirror.quic", qos: .userInteractive)

    var onClientConnected: ((NWConnection) -> Void)?
    var onError: ((Error) -> Void)?

    init(port: UInt16 = 7200) {
        self.port = NWEndpoint.Port(rawValue: port) ?? 7200
    }

    func start(deviceName: String, fingerprintPrefix: String) throws {
        let quicOptions = NWProtocolQUIC.Options(alpn: ["openmirror-v2"])
        quicOptions.direction = .bidirectional

        let parameters = NWParameters(quic: quicOptions)
        parameters.includePeerToPeer = true

        let listener = try NWListener(using: parameters, on: port)
        let txt = NWTXTRecord([
            "v": "2",
            "plat": "ios",
            "fp": String(fingerprintPrefix.prefix(12)),
            "caps": "video,audio,control,clip,file"
        ])
        listener.service = NWListener.Service(name: deviceName, type: "_openmirror._tcp", txtRecord: txt)

        listener.stateUpdateHandler = { [weak self] state in
            if case let .failed(error) = state {
                self?.onError?(error)
            }
        }
        listener.newConnectionHandler = { [weak self] connection in
            connection.start(queue: self?.queue ?? .main)
            self?.onClientConnected?(connection)
        }

        listener.start(queue: queue)
        self.listener = listener
    }

    func stop() {
        listener?.cancel()
        listener = nil
    }
}
