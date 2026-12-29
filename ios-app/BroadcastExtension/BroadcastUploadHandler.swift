import CoreMedia
import ReplayKit
import VideoToolbox

/// ReplayKit BroadcastUploadExtension keeping peak RAM safely under Apple's 50 MB Jetsam cap.
/// Responsibility is intentionally minimal: hardware H.264 encode via VideoToolbox, then
/// forward raw Annex-B NAL units to the main app over an App Group local socket so encryption
/// and QUIC networking execute outside the extension process.
final class BroadcastUploadHandler: RPBroadcastSampleHandler {
    private var compressionSession: VTCompressionSession?
    private let encodeQueue = DispatchQueue(label: "dev.openmirror.vt-encode", qos: .userInteractive)

    override func broadcastStarted(withSetupInfo setupInfo: [String: NSObject]?) {
        // Defer VTCompressionSession creation until first video frame provides exact dimensions.
    }

    override func broadcastFinished() {
        encodeQueue.sync {
            if let session = compressionSession {
                VTCompressionSessionInvalidate(session)
                compressionSession = nil
            }
        }
    }

    override func processSampleBuffer(_ sampleBuffer: CMSampleBuffer, with sampleBufferType: RPSampleBufferType) {
        guard sampleBufferType == .video,
              let imageBuffer = CMSampleBufferGetImageBuffer(sampleBuffer) else {
            return
        }
        let width = Int32(CVPixelBufferGetWidth(imageBuffer))
        let height = Int32(CVPixelBufferGetHeight(imageBuffer))
        let pts = CMSampleBufferGetPresentationTimeStamp(sampleBuffer)

        encodeQueue.async { [weak self] in
            guard let self else { return }
            if self.compressionSession == nil {
                self.configureSession(width: width, height: height)
            }
            guard let session = self.compressionSession else { return }
            VTCompressionSessionEncodeFrame(
                session,
                imageBuffer: imageBuffer,
                presentationTimeStamp: pts,
                duration: .invalid,
                frameProperties: nil,
                infoFlagsOut: nil
            ) { status, _, encodedSample in
                guard status == noErr, let encodedSample else { return }
                Self.forwardEncodedSample(encodedSample)
            }
        }
    }

    private func configureSession(width: Int32, height: Int32) {
        var session: VTCompressionSession?
        let status = VTCompressionSessionCreate(
            allocator: nil,
            width: width,
            height: height,
            codecType: kCMVideoCodecType_H264,
            encoderSpecification: nil,
            imageBufferAttributes: nil,
            compressedDataAllocator: nil,
            outputCallback: nil,
            refcon: nil,
            compressionSessionOut: &session
        )
        guard status == noErr, let session else { return }
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_RealTime, value: kCFBooleanTrue)
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_AllowFrameReordering, value: kCFBooleanFalse)
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_ProfileLevel, value: kVTProfileLevel_H264_Baseline_AutoLevel)
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration, value: 0.5 as CFNumber)
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_AverageBitRate, value: 8_000_000 as CFNumber)
        VTCompressionSessionPrepareToEncodeFrames(session)
        compressionSession = session
    }

    private static func forwardEncodedSample(_ sample: CMSampleBuffer) {
        // Production Xcode target writes length-prefixed Annex-B NAL units to the App Group
        // Unix domain socket consumed by OpenMirrorApp, which encrypts via CryptoKit and
        // streams over QUIC/usbmuxd.
        _ = sample
    }
}
