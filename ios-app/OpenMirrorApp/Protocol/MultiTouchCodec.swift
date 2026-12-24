import Foundation

/// One pointer sample inside an append-only ControlEvent::MultiTouch (variant 7).
struct TouchPointer: Equatable {
    let pointerId: Int
    let action: Int // 0=Down, 1=Up, 2=Move, 3=Cancel
    let x: Float
    let y: Float
    let pressure: Float
}

struct MultiTouchEvent: Equatable {
    let pointers: [TouchPointer]
    let timestampUs: UInt64
}

/// Rust-compatible bincode codec for ControlEvent::MultiTouch (#96).
/// Layout: [4B LE variant=7][8B LE count][count * (4B id, 4B action, 4B x,
/// 4B y, 4B pressure)][8B LE timestamp_us]. Bounds match Rust/Kotlin and are
/// checked before allocating the pointer list.
enum MultiTouchCodec {
    static let variant: UInt32 = 7
    static let maxPointers: Int = 10
    static let maxPointerId: Int = 31

    static func encode(_ event: MultiTouchEvent) -> Data? {
        guard isValid(event.pointers) else { return nil }
        var data = Data()
        appendU32(variant, to: &data)
        appendU64(UInt64(event.pointers.count), to: &data)
        for p in event.pointers {
            appendU32(UInt32(bitPattern: Int32(p.pointerId)), to: &data)
            appendU32(UInt32(bitPattern: Int32(p.action)), to: &data)
            appendU32(p.x.bitPattern, to: &data)
            appendU32(p.y.bitPattern, to: &data)
            appendU32(p.pressure.bitPattern, to: &data)
        }
        appendU64(event.timestampUs, to: &data)
        return data
    }

    static func decode(_ data: Data) -> MultiTouchEvent? {
        guard data.count >= 20 else { return nil }
        guard readU32(data, 0) == variant else { return nil }
        guard let count64 = readU64(data, 4),
              count64 >= 1, count64 <= UInt64(maxPointers) else { return nil }
        let count = Int(count64)
        guard data.count == 12 + count * 20 + 8 else { return nil }
        var seen = [Bool](repeating: false, count: maxPointerId + 1)
        var pointers: [TouchPointer] = []
        pointers.reserveCapacity(count)
        for i in 0..<count {
            let off = 12 + i * 20
            guard let rawId = readI32(data, off),
                  rawId >= 0, rawId <= maxPointerId, !seen[rawId] else { return nil }
            seen[rawId] = true
            guard let rawAction = readI32(data, off + 4),
                  rawAction >= 0, rawAction <= 3 else { return nil }
            guard let xBits = readU32(data, off + 8),
                  let yBits = readU32(data, off + 12),
                  let pressureBits = readU32(data, off + 16) else { return nil }
            let x = Float(bitPattern: xBits)
            let y = Float(bitPattern: yBits)
            let pressure = Float(bitPattern: pressureBits)
            guard x.isFinite, y.isFinite, x >= 0, y >= 0,
                  pressure.isFinite, pressure >= 0, pressure <= 1 else { return nil }
            pointers.append(
                TouchPointer(
                    pointerId: rawId,
                    action: rawAction,
                    x: x,
                    y: y,
                    pressure: pressure
                )
            )
        }
        guard let timestampUs = readU64(data, 12 + count * 20) else { return nil }
        return MultiTouchEvent(pointers: pointers, timestampUs: timestampUs)
    }

    private static func isValid(_ pointers: [TouchPointer]) -> Bool {
        guard !pointers.isEmpty, pointers.count <= maxPointers else { return false }
        var seen = [Bool](repeating: false, count: maxPointerId + 1)
        for p in pointers {
            guard p.pointerId >= 0, p.pointerId <= maxPointerId, !seen[p.pointerId] else {
                return false
            }
            seen[p.pointerId] = true
            guard p.action >= 0, p.action <= 3 else { return false }
            guard p.x.isFinite, p.y.isFinite, p.x >= 0, p.y >= 0 else { return false }
            guard p.pressure.isFinite, p.pressure >= 0, p.pressure <= 1 else { return false }
        }
        return true
    }

    private static func appendU32(_ value: UInt32, to data: inout Data) {
        var le = value.littleEndian
        withUnsafeBytes(of: &le) { data.append(contentsOf: $0) }
    }

    private static func appendU64(_ value: UInt64, to data: inout Data) {
        var le = value.littleEndian
        withUnsafeBytes(of: &le) { data.append(contentsOf: $0) }
    }

    private static func readU32(_ data: Data, _ offset: Int) -> UInt32? {
        guard offset >= 0, offset + 4 <= data.count else { return nil }
        let base = data.startIndex + offset
        return UInt32(data[base])
            | (UInt32(data[base + 1]) << 8)
            | (UInt32(data[base + 2]) << 16)
            | (UInt32(data[base + 3]) << 24)
    }

    private static func readU64(_ data: Data, _ offset: Int) -> UInt64? {
        guard let lo = readU32(data, offset), let hi = readU32(data, offset + 4) else {
            return nil
        }
        return UInt64(lo) | (UInt64(hi) << 32)
    }

    private static func readI32(_ data: Data, _ offset: Int) -> Int? {
        guard let raw = readU32(data, offset) else { return nil }
        return Int(Int32(bitPattern: raw))
    }
}
