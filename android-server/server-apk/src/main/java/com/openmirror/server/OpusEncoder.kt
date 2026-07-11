package com.openmirror.server

import android.util.Log
import java.nio.ByteBuffer

/**
 * Opus encoder for audio compression.
 * Uses Android's MediaCodec for Opus encoding.
 */
class OpusEncoder(
    private val sampleRate: Int = 44100,
    private val channels: Int = 1,
    private val bitrate: Int = 128000
) {
    private var encoder: android.media.MediaCodec? = null
    @Volatile
    private var isEncoding = false
    
    var onEncodedFrame: ((ByteArray, Int, Long) -> Unit)? = null
    var onEncoderError: ((Exception) -> Unit)? = null
    
    fun start() {
        if (isEncoding) return
        
        try {
            val format = android.media.MediaFormat.createAudioFormat(
                "audio/opus",
                sampleRate,
                channels
            ).apply {
                setInteger(android.media.MediaFormat.KEY_BIT_RATE, bitrate)
                setInteger(android.media.MediaFormat.KEY_MAX_INPUT_SIZE, 4096)
            }
            
            encoder = android.media.MediaCodec.createEncoderByType("audio/opus")
            encoder?.configure(format, null, null, android.media.MediaCodec.CONFIGURE_FLAG_ENCODE)
            encoder?.start()
            isEncoding = true
            
            // Start output thread
            Thread({
                val bufferInfo = android.media.MediaCodec.BufferInfo()
                while (isEncoding) {
                    val outputIndex = encoder?.dequeueOutputBuffer(bufferInfo, 10000) ?: -1
                    when {
                        outputIndex >= 0 -> {
                            val outputBuffer = encoder?.getOutputBuffer(outputIndex)
                            if (outputBuffer != null && bufferInfo.size > 0) {
                                val data = ByteArray(bufferInfo.size)
                                outputBuffer.get(data)
                                val timestamp = bufferInfo.presentationTimeUs
                                onEncodedFrame?.invoke(data, data.size, timestamp)
                            }
                            encoder?.releaseOutputBuffer(outputIndex, false)
                        }
                        outputIndex == android.media.MediaCodec.INFO_TRY_AGAIN_LATER -> {
                            // No output available yet
                        }
                    }
                }
            }, "OpusEncoder").start()
            
            Log.i(TAG, "Opus encoder started: ${sampleRate}Hz, ${channels}ch, ${bitrate}bps")
        } catch (e: Exception) {
            Log.e(TAG, "Failed to start Opus encoder", e)
            onEncoderError?.invoke(e)
            stop()
        }
    }
    
    fun encode(pcmData: ByteArray, timestamp: Long) {
        if (!isEncoding) return
        
        try {
            val inputIndex = encoder?.dequeueInputBuffer(10000) ?: -1
            if (inputIndex >= 0) {
                val inputBuffer = encoder?.getInputBuffer(inputIndex)
                inputBuffer?.clear()
                inputBuffer?.put(pcmData)
                encoder?.queueInputBuffer(inputIndex, 0, pcmData.size, timestamp, 0)
            }
        } catch (e: Exception) {
            Log.e(TAG, "Encode error", e)
        }
    }
    
    fun stop() {
        isEncoding = false
        
        try {
            encoder?.stop()
            encoder?.release()
        } catch (e: Exception) {
            Log.w(TAG, "Error stopping encoder", e)
        }
        
        encoder = null
        Log.i(TAG, "Opus encoder stopped")
    }
    
    companion object {
        private const val TAG = "OpusEncoder"
    }
}
