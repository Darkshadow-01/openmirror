package com.openmirror.server

import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.util.Log
import java.nio.ByteBuffer

/**
 * Captures system audio using REMOTE_SUBMIX source.
 * Requires CAPTURE_AUDIO_OUTPUT permission (system signature only).
 */
class AudioCapture(
    private val sampleRate: Int = 44100,
    private val channelConfig: Int = AudioFormat.CHANNEL_IN_MONO,
    private val audioFormat: Int = AudioFormat.ENCODING_PCM_16BIT
) {
    private var audioRecord: AudioRecord? = null
    private var captureThread: Thread? = null
    @Volatile
    private var isCapturing = false
    private val stopLock = Any()
    
    var onAudioData: ((ByteArray, Int) -> Unit)? = null
    var onCaptureError: ((Exception) -> Unit)? = null
    
    private val bufferSize: Int by lazy {
        val minSize = AudioRecord.getMinBufferSize(sampleRate, channelConfig, audioFormat)
        maxOf(minSize, 4096)
    }
    
    fun start() {
        if (isCapturing) return
        
        try {
            audioRecord = AudioRecord(
                MediaRecorder.AudioSource.REMOTE_SUBMIX,
                sampleRate,
                channelConfig,
                audioFormat,
                bufferSize
            )
            
            if (audioRecord?.state != AudioRecord.STATE_INITIALIZED) {
                throw IllegalStateException("AudioRecord failed to initialize")
            }
            
            audioRecord?.startRecording()
            isCapturing = true
            
            captureThread = Thread({
                val buffer = ByteArray(bufferSize)
                while (true) {
                    synchronized(stopLock) {
                        if (!isCapturing) break
                    }
                    val bytesRead = audioRecord?.read(buffer, 0, buffer.size) ?: -1
                    if (bytesRead > 0) {
                        val data = buffer.copyOf(bytesRead)
                        onAudioData?.invoke(data, bytesRead)
                    } else if (bytesRead < 0) {
                        Log.e(TAG, "AudioRecord read error: $bytesRead")
                        break
                    }
                }
            }, "AudioCapture").apply {
                priority = Thread.MAX_PRIORITY
                start()
            }
            
            Log.i(TAG, "Audio capture started: ${sampleRate}Hz, buffer=${bufferSize}bytes")
        } catch (e: Exception) {
            Log.e(TAG, "Failed to start audio capture", e)
            onCaptureError?.invoke(e)
            stop()
        }
    }
    
    fun stop() {
        synchronized(stopLock) {
            isCapturing = false
        }
        captureThread?.join(1000)
        captureThread = null
        
        try {
            audioRecord?.stop()
            audioRecord?.release()
        } catch (e: Exception) {
            Log.w(TAG, "Error stopping AudioRecord", e)
        }
        
        audioRecord = null
        Log.i(TAG, "Audio capture stopped")
    }
    
    companion object {
        private const val TAG = "AudioCapture"
    }
}
