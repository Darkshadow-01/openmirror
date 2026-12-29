package com.openmirror.app

data class RotatedLuminance(
    val data: ByteArray,
    val width: Int,
    val height: Int,
)

// Rotates a packed luminance plane clockwise so ZXing reads QR codes in portrait.
internal fun rotateLuminanceClockwise(
    data: ByteArray,
    width: Int,
    height: Int,
    degrees: Int,
): RotatedLuminance {
    val normalized = ((degrees % 360) + 360) % 360
    if (normalized == 0) return RotatedLuminance(data, width, height)
    val out = ByteArray(width * height)
    when (normalized) {
        90 -> {
            val newWidth = height
            for (y in 0 until height) {
                for (x in 0 until width) {
                    out[x * newWidth + (height - 1 - y)] = data[y * width + x]
                }
            }
            return RotatedLuminance(out, newWidth, width)
        }
        180 -> {
            for (y in 0 until height) {
                for (x in 0 until width) {
                    out[(height - 1 - y) * width + (width - 1 - x)] = data[y * width + x]
                }
            }
            return RotatedLuminance(out, width, height)
        }
        270 -> {
            val newWidth = height
            for (y in 0 until height) {
                for (x in 0 until width) {
                    out[(width - 1 - x) * newWidth + y] = data[y * width + x]
                }
            }
            return RotatedLuminance(out, newWidth, width)
        }
        else -> return RotatedLuminance(data, width, height)
    }
}
