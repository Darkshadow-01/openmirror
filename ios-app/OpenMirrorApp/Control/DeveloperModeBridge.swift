import Foundation

/// Day-one iOS control bridge targeting a local Developer Mode XCTest / WebDriverAgent runner.
/// Requires on iPhone:
///   1. Settings -> Privacy & Security -> Developer Mode = ON
///   2. Settings -> Developer -> Enable UI Automation = ON
/// Note: iOS displays its system "Automation Running" banner while active.
final class DeveloperModeBridge {
    private let baseURL: URL
    private let session: URLSession
    private var wdaSessionId: String?

    init(port: UInt16 = 8100) {
        self.baseURL = URL(string: "http://127.0.0.1:\(port)")!
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = 3
        self.session = URLSession(configuration: config)
    }

    func createSession() async throws {
        var req = URLRequest(url: baseURL.appendingPathComponent("session"))
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try JSONSerialization.data(withJSONObject: ["capabilities": [:]])
        let (data, _) = try await session.data(for: req)
        if let json = try JSONSerialization.jsonObject(with: data) as? [String: Any],
           let sid = json["sessionId"] as? String {
            self.wdaSessionId = sid
        }
    }

    /// Sends a clamped device-pixel tap through the active WDA session.
    func sendTap(x: Double, y: Double, screenW: Double, screenH: Double) async throws {
        guard let sid = wdaSessionId else { return }
        let cx = max(0, min(screenW, x))
        let cy = max(0, min(screenH, y))
        var req = URLRequest(url: baseURL.appendingPathComponent("session/\(sid)/wda/tap/0"))
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try JSONSerialization.data(withJSONObject: ["x": cx, "y": cy])
        _ = try await session.data(for: req)
    }

    /// Presses the iOS Home button via the WDA runner.
    func pressHome() async throws {
        var req = URLRequest(url: baseURL.appendingPathComponent("wda/homescreen"))
        req.httpMethod = "POST"
        _ = try await session.data(for: req)
    }
}
