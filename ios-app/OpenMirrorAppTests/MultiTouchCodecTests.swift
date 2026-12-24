import XCTest
@testable import OpenMirrorApp

/// #96 golden vector: base64 of ControlEvent::MultiTouch variant 7 emitted by
/// Rust gen_vectors.rs into crates/core/tests/crypto-vectors.json. The Rust
/// contract test pins this literal against the generated JSON.
final class MultiTouchCodecTests: XCTestCase {
    private let goldenBase64 =
        "BwAAAAIAAAAAAAAAAAAAAAIAAAAAAMhCAABIQwAAQD8BAAAAAgAAAAAAlkMAAMhDAAAAP0DiAQAAAAAA"

    func testMatchesRustGoldenVectorByteForByte() throws {
        let raw = try XCTUnwrap(Data(base64Encoded: goldenBase64))
        let event = try XCTUnwrap(MultiTouchCodec.decode(raw))
        XCTAssertEqual(event.timestampUs, 123_456)
        XCTAssertEqual(event.pointers.count, 2)
        XCTAssertEqual(
            event.pointers[0],
            TouchPointer(pointerId: 0, action: 2, x: 100, y: 200, pressure: 0.75)
        )
        XCTAssertEqual(
            event.pointers[1],
            TouchPointer(pointerId: 1, action: 2, x: 300, y: 400, pressure: 0.5)
        )
        XCTAssertEqual(MultiTouchCodec.encode(event), raw)
    }

    func testRejectsMalformedAndOversizedInputs() throws {
        let raw = try XCTUnwrap(Data(base64Encoded: goldenBase64))
        XCTAssertNil(MultiTouchCodec.decode(Data()))
        XCTAssertNil(MultiTouchCodec.decode(raw.dropLast()))
        XCTAssertNil(MultiTouchCodec.decode(raw + Data([0])))
        var hostile = Data([7, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f])
        XCTAssertNil(MultiTouchCodec.decode(hostile))
        hostile.append(contentsOf: [UInt8](repeating: 0, count: 8))
        XCTAssertNil(MultiTouchCodec.decode(hostile))
        XCTAssertNil(MultiTouchCodec.encode(MultiTouchEvent(pointers: [], timestampUs: 0)))
        let tooMany = (0...MultiTouchCodec.maxPointers).map {
            TouchPointer(pointerId: $0, action: 0, x: 1, y: 2, pressure: 1)
        }
        XCTAssertNil(MultiTouchCodec.encode(MultiTouchEvent(pointers: tooMany, timestampUs: 0)))
        let badPressure = TouchPointer(pointerId: 0, action: 0, x: 1, y: 2, pressure: 1.5)
        XCTAssertNil(MultiTouchCodec.encode(MultiTouchEvent(pointers: [badPressure], timestampUs: 0)))
    }
}
