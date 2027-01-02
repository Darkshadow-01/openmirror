package com.openmirror.app

import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.MultiFormatReader
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer

class QrAnalyzer(private val onDecoded: (String) -> Unit) : ImageAnalysis.Analyzer {
    private val reader = MultiFormatReader().apply {
        setHints(
            mapOf(
                DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE),
                DecodeHintType.TRY_HARDER to true,
            ),
        )
    }

    @Volatile
    private var done = false

    override fun analyze(image: ImageProxy) {
        try {
            if (done) return
            val plane = image.planes[0]
            val width = image.width
            val height = image.height
            val buffer = plane.buffer
            val rowStride = plane.rowStride
            val yPlane = ByteArray(width * height)
            for (row in 0 until height) {
                val start = row * rowStride
                if (start + width > buffer.limit()) break
                buffer.position(start)
                buffer.get(yPlane, row * width, width)
            }
            val rotated = rotateLuminanceClockwise(
                yPlane,
                width,
                height,
                image.imageInfo.rotationDegrees,
            )
            val source = PlanarYUVLuminanceSource(
                rotated.data,
                rotated.width,
                rotated.height,
                0,
                0,
                rotated.width,
                rotated.height,
                false,
            )
            val result = reader.decodeWithState(BinaryBitmap(HybridBinarizer(source)))
            done = true
            onDecoded(result.text)
        } catch (_: ReaderException) {
            // No QR code in this frame.
        } catch (_: Exception) {
            // Ignore malformed camera frames; the next frame gets another attempt.
        } finally {
            reader.reset()
            image.close()
        }
    }
}
