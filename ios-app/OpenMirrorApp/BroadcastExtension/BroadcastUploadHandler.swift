import ReplayKit
import AVFoundation
import VideoToolbox

class BroadcastUploadHandler: RPBroadcastSampleHandler {
    private var compressionSession: VTCompressionSession?
    private var DarwinSocket: Int32 = -1
    private let queue = DispatchQueue(label: "com.openmirror.broadcast", qos: .userInitiated)
    
    // Bitrate adaptation
    private var currentBitrate: Int = 4_000_000
    private let minBitrate: Int = 1_000_000
    private let maxBitrate: Int = 8_000_000
    private var recentEncodeTimes: [TimeInterval] = []
    private let maxSamples = 30
    
    override func broadcastStarted(withSetupInfo setupInfo: [String: NSObject]?) {
        super.broadcastStarted(withSetupInfo: setupInfo)
        setupCompressionSession()
        setupDarwinSocket()
    }
    
    override func broadcastPaused() {
        super.broadcastPaused()
    }
    
    override func broadcastResumed() {
        super.broadcastResumed()
    }
    
    override func broadcastFinished() {
        super.broadcastFinished()
        cleanupCompressionSession()
        cleanupDarwinSocket()
    }
    
    override func processSampleBuffer(_ sampleBuffer: CMSampleBuffer, with sampleBufferType: RPSampleBufferType) {
        guard sampleBufferType == .screen else { return }
        guard let pixelBuffer = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
        
        let width = CVPixelBufferGetWidthOfPlane(pixelBuffer, 0)
        let height = CVPixelBufferGetHeightOfPlane(pixelBuffer, 0)
        
        if needsResolutionChange(width: width, height: height) {
            resetCompressionSession(width: width, height: height)
        }
        
        let timestamp = CMSampleBufferGetPresentationTimeStamp(sampleBuffer)
        encodeAndSend(pixelBuffer: pixelBuffer, timestamp: timestamp)
    }
    
    private var lastWidth: Int = 0
    private var lastHeight: Int = 0
    
    private func needsResolutionChange(width: Int, height: Int) -> Bool {
        return compressionSession == nil || width != lastWidth || height != lastHeight
    }
    
    private func resetCompressionSession(width: Int, height: Int) {
        cleanupCompressionSession()
        lastWidth = width
        lastHeight = height
        
        var session: VTCompressionSession?
        let status = VTCompressionSessionCreate(
            allocator: nil,
            width: Int32(width),
            height: Int32(height),
            codecType: kCMVideoCodecType_H264,
            encoderSpecification: nil,
            imageBufferAttributes: nil,
            compressedDataAllocator: nil,
            outputCallback: compressionCallback,
            refcon: Unmanaged.passUnretained(self).toOpaque(),
            compressionSessionOut: &session
        )
        
        guard status == noErr, let session = session else {
            print("Failed to create compression session: \(status)")
            return
        }
        
        configureSession(session)
        VTCompressionSessionPrepareToEncodeFrames(session)
        self.compressionSession = session
    }
    
    private func setupCompressionSession() {
        let width = CVPixelBufferGetWidthOfPlane(pixelBuffer, 0)
        let height = CVPixelBufferGetHeightOfPlane(pixelBuffer, 0)
        
        var session: VTCompressionSession?
        let status = VTCompressionSessionCreate(
            allocator: nil,
            width: Int32(width),
            height: Int32(height),
            codecType: kCMVideoCodecType_H264,
            encoderSpecification: nil,
            imageBufferAttributes: nil,
            compressedDataAllocator: nil,
            outputCallback: compressionCallback,
            refcon: Unmanaged.passUnretained(self).toOpaque(),
            compressionSessionOut: &session
        )
        
        guard status == noErr, let session = session else {
            print("Failed to create compression session: \(status)")
            return
        }
        
        configureSession(session)
        VTCompressionSessionPrepareToEncodeFrames(session)
        self.compressionSession = session
    }
    
    private func configureSession(_ session: VTCompressionSession) {
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_RealTime, value: kCFBooleanTrue)
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_ProfileLevel, value: kVTProfileLevel_H264_High_AutoLevel)
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_MaxKeyFrameInterval, value: NSNumber(value: 30))
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_AverageBitRate, value: NSNumber(value: currentBitrate))
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_DataRateLimits, value: [NSNumber(value: Int(Double(currentBitrate) * 1.25)), NSNumber(value: 1.0)] as CFArray)
    }
    
    private func cleanupCompressionSession() {
        guard let session = compressionSession else { return }
        VTCompressionSessionCompleteFrames(session, untilPresentationTimeStamp: .invalid)
        VTCompressionSessionInvalidate(session)
        self.compressionSession = nil
    }
    
    private func setupDarwinSocket() {
        let socketPath = "/tmp/openmirror_ios_\(ProcessInfo.processInfo.processIdentifier)"
        
        DarwinSocket = socket(AF_UNIX, SOCK_STREAM, 0)
        guard DarwinSocket >= 0 else {
            print("Failed to create Darwin socket")
            return
        }
        
        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        withUnsafeMutablePointer(to: &addr.sun_path) { ptr in
            let pathPtr = UnsafeMutableRawPointer(ptr).assumingMemoryBound(to: CChar.self)
            _ = socketPath.withCString { strncpy(pathPtr, $0, 104) }
        }
        
        let len = socklen_t(MemoryLayout<sockaddr_un>.size)
        let result = withUnsafePointer(to: &addr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sockPtr in
                connect(DarwinSocket, sockPtr, len)
            }
        }
        
        guard result >= 0 else {
            print("Failed to connect Darwin socket: \(result)")
            DarwinSocket = -1
            return
        }
    }
    
    private func cleanupDarwinSocket() {
        if DarwinSocket >= 0 {
            close(DarwinSocket)
            DarwinSocket = -1
        }
    }
    
    private func encodeAndSend(pixelBuffer: CVPixelBuffer, timestamp: CMTime) {
        guard let session = compressionSession else { return }
        
        let startTime = CFAbsoluteTimeGetCurrent()
        let presentationTimeStamp = CMTimeMake(value: Int64(timestamp.value), timescale: timestamp.timescale)
        
        let status = VTCompressionSessionEncodeFrame(
            session,
            imageBuffer: pixelBuffer,
            presentationTimeStamp: presentationTimeStamp,
            duration: .invalid,
            frameProperties: nil,
            sourceFrameRefcon: nil,
            infoFlagsOut: nil
        )
        
        let elapsed = CFAbsoluteTimeGetCurrent() - startTime
        trackEncodeTime(elapsed)
        
        if status != noErr {
            print("Failed to encode frame: \(status)")
        }
    }
    
    private func trackEncodeTime(_ time: TimeInterval) {
        recentEncodeTimes.append(time)
        if recentEncodeTimes.count > maxSamples {
            recentEncodeTimes.removeFirst()
        }
        adaptBitrate()
    }
    
    private func adaptBitrate() {
        guard recentEncodeTimes.count >= 10 else { return }
        let avgEncodeTime = recentEncodeTimes.reduce(0, +) / Double(recentEncodeTimes.count)
        
        // ponytail: simple AIMD - increase if fast, decrease if slow
        if avgEncodeTime < 0.008 {
            currentBitrate = min(currentBitrate + 500_000, maxBitrate)
        } else if avgEncodeTime > 0.016 {
            currentBitrate = max(currentBitrate / 2, minBitrate)
        }
        
        guard let session = compressionSession else { return }
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_AverageBitRate, value: NSNumber(value: currentBitrate))
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_DataRateLimits, value: [NSNumber(value: Int(Double(currentBitrate) * 1.25)), NSNumber(value: 1.0)] as CFArray)
    }
    
    private func sendH264Frame(_ data: Data, isKeyFrame: Bool) {
        guard DarwinSocket >= 0 else { return }
        
        var header = Data()
        header.append(isKeyFrame ? 0x01 : 0x00)
        header.append(Data([UInt8((data.count >> 24) & 0xFF),
                           UInt8((data.count >> 16) & 0xFF),
                           UInt8((data.count >> 8) & 0xFF),
                           UInt8(data.count & 0xFF)]))
        
        let totalData = header + data
        totalData.withUnsafeBytes { buffer in
            _ = send(DarwinSocket, buffer.baseAddress!, buffer.count, 0)
        }
    }
}

private func compressionCallback(
    outputCallbackRefCon: UnsafeMutableRawPointer?,
    sourceFrameRefCon: UnsafeMutableRawPointer?,
    status: OSStatus,
    infoFlags: VTEncodeInfoFlags,
    sampleBuffer: CMSampleBuffer?
) {
    guard status == noErr,
          let sampleBuffer = sampleBuffer,
          let handler = outputCallbackRefCon.map({ Unmanaged<BroadcastUploadHandler>.fromOpaque($0).takeUnretainedValue() }) else {
        return
    }
    
    guard let dataBuffer = CMSampleBufferGetDataBuffer(sampleBuffer) else { return }
    
    var totalLength = 0
    var dataPointer: UnsafeMutablePointer<Int8>?
    CMBlockBufferGetDataPointer(dataBuffer, atOffset: 0, lengthAtOffsetOut: nil, totalLengthOut: &totalLength, dataPointerOut: &dataPointer)
    
    guard let dataPointer = dataPointer, totalLength > 0 else { return }
    
    let data = Data(bytes: dataPointer, count: totalLength)
    
    let isKeyFrame = sampleBuffer.containsAttachment(key: kCMSampleAttachmentKey_DependsOnOthers) == false
    
    handler.sendH264Frame(data, isKeyFrame: isKeyFrame)
}
