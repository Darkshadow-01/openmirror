package com.openmirror.server

import android.annotation.TargetApi
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioPlaybackCaptureConfiguration
import android.media.AudioRecord
import android.media.MediaCodec
import android.media.MediaFormat
import android.media.projection.MediaProjection
import android.os.Build
import android.util.Log
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Phase 2e audio capture (PHASE_2 §3 stream 2): `AudioPlaybackCapture` →
 * Opus 48 kHz, mono, 20 ms frames (960 samples), emitted as raw Opus packets
 * for [AudioFrame] (`FRAME_TYPE_AUDIO` 0x06).
 *
 * API 29+ only. Requires RECORD_AUDIO. Uses the platform `audio/opus`
 * MediaCodec encoder; if a device has no Opus encoder the capture loop logs
 * and stops (no silent fallback / no PCM on the wire).
 */
class AudioStreamer(
    private val projection: MediaProjection,
    private val onUnavailable: (() -> Unit)? = null,
    private val onOpusFrame: (seq: Long, timestampUs: Long, opus: ByteArray) -> Unit,
) {
    private val running = AtomicBoolean(false)
    private var thread: Thread? = null

    fun start(): Boolean {
        if (Build.VERSION.SDK_INT < 29) {
            Log.w(TAG, "AudioPlaybackCapture requires API 29")
            return false
        }
        if (!running.compareAndSet(false, true)) return true
        thread = Thread({ captureLoop() }, "audio-capture").apply {
            isDaemon = true
            start()
        }
        return true
    }

    @TargetApi(29)
    private fun captureLoop() {
        var record: AudioRecord? = null
        var encoder: MediaCodec? = null
        try {
            val minBuffer = AudioRecord.getMinBufferSize(SAMPLE_RATE, CHANNEL_MASK, ENCODING_16BIT)
            val captureConfig = AudioPlaybackCaptureConfiguration.Builder(projection)
                .addMatchingUsage(AudioAttributes.USAGE_MEDIA)
                .addMatchingUsage(AudioAttributes.USAGE_GAME)
                .addMatchingUsage(AudioAttributes.USAGE_UNKNOWN)
                .build()
            val format = AudioFormat.Builder()
                .setEncoding(ENCODING_16BIT)
                .setSampleRate(SAMPLE_RATE)
                .setChannelMask(CHANNEL_MASK)
                .build()
            val rec = AudioRecord.Builder()
                .setAudioFormat(format)
                .setBufferSizeInBytes(maxOf(minBuffer * 2, FRAME_BYTES * 4))
                .setAudioPlaybackCaptureConfig(captureConfig)
                .build()
            record = rec
            if (rec.state != AudioRecord.STATE_INITIALIZED) {
                Log.w(TAG, "AudioRecord not initialized (RECORD_AUDIO granted?)")
                return
            }

            val codecFormat = MediaFormat.createAudioFormat(MIME_OPUS, SAMPLE_RATE, CHANNELS).apply {
                setInteger(MediaFormat.KEY_BIT_RATE, BIT_RATE)
                setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, FRAME_BYTES)
            }
            val enc = MediaCodec.createEncoderByType(MIME_OPUS)
            encoder = enc
            enc.configure(codecFormat, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            enc.start()
            rec.startRecording()

            val pcm = ByteArray(FRAME_BYTES)
            val info = MediaCodec.BufferInfo()
            var seq = 0L
            while (running.get()) {
                var read = 0
                while (read < pcm.size && running.get()) {
                    val n = rec.read(pcm, read, pcm.size - read)
                    if (n <= 0) break
                    read += n
                }
                if (read < pcm.size) continue

                val inIndex = enc.dequeueInputBuffer(10_000)
                if (inIndex >= 0) {
                    val buffer = enc.getInputBuffer(inIndex)
                    if (buffer != null) {
                        buffer.clear()
                        buffer.put(pcm)
                        enc.queueInputBuffer(
                            inIndex,
                            0,
                            pcm.size,
                            seq * FRAME_DURATION_US,
                            0,
                        )
                    } else {
                        enc.queueInputBuffer(inIndex, 0, 0, 0, 0)
                    }
                }

                while (true) {
                    val outIndex = enc.dequeueOutputBuffer(info, 0)
                    if (outIndex < 0) break
                    val outBuffer = enc.getOutputBuffer(outIndex)
                    if (outBuffer != null &&
                        info.size > 0 &&
                        (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG) == 0
                    ) {
                        val opus = ByteArray(info.size)
                        outBuffer.position(info.offset)
                        outBuffer.get(opus, 0, info.size)
                        val frameSeq = seq++
                        onOpusFrame(frameSeq, info.presentationTimeUs, opus)
                    }
                    enc.releaseOutputBuffer(outIndex, false)
                }
            }
        } catch (e: Throwable) {
            Log.w(TAG, "audio capture stopped: ${e.javaClass.simpleName}: ${e.message}")
        } finally {
            // True only when capture died on its own (not stop()): report the
            // device honestly unavailable so the desktop doesn't wait silently.
            if (running.getAndSet(false)) {
                onUnavailable?.invoke()
            }
            try {
                record?.stop()
            } catch (_: Throwable) {
            }
            try {
                record?.release()
            } catch (_: Throwable) {
            }
            try {
                encoder?.stop()
            } catch (_: Throwable) {
            }
            try {
                encoder?.release()
            } catch (_: Throwable) {
            }
        }
    }

    fun stop() {
        running.set(false)
        try {
            thread?.join(300)
        } catch (_: InterruptedException) {
        }
        thread = null
    }

    companion object {
        private const val TAG = "OpenMirrorAudio"
        private const val SAMPLE_RATE = AUDIO_OPUS_SAMPLE_RATE_HZ // 48000
        private const val CHANNELS = 1
        private const val CHANNEL_MASK = AudioFormat.CHANNEL_IN_MONO
        private const val ENCODING_16BIT = AudioFormat.ENCODING_PCM_16BIT
        private const val MIME_OPUS = "audio/opus"
        private const val BIT_RATE = 64_000
        // 48000 Hz * 20 ms = 960 samples * 2 bytes (mono PCM16).
        private const val FRAME_BYTES = 1_920
        private const val FRAME_DURATION_US = AUDIO_OPUS_FRAME_DURATION_MS * 1_000L
    }
}
