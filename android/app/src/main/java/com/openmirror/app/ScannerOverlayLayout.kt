package com.openmirror.app

data class ScannerViewfinder(
    val left: Float,
    val top: Float,
    val right: Float,
    val bottom: Float,
) {
    val width: Float get() = right - left
    val height: Float get() = bottom - top
}

/** Viewfinder square centered in the space above the scanner guidance panel. */
object ScannerOverlayLayout {
    fun viewfinder(viewWidth: Float, viewHeight: Float, density: Float): ScannerViewfinder {
        val safeDensity = density.coerceAtLeast(0.1f)
        val width = viewWidth.coerceAtLeast(1f)
        val height = viewHeight.coerceAtLeast(1f)
        val sideMargin = 24f * safeDensity
        val topReserve = minOf(56f * safeDensity, height * 0.16f)
        val bottomReserve = minOf(176f * safeDensity, height * 0.46f)
        val availableHeight = (height - topReserve - bottomReserve).coerceAtLeast(1f)
        val side = minOf(width - 2f * sideMargin, availableHeight).coerceAtLeast(1f)
        val left = ((width - side) / 2f).coerceAtLeast(0f)
        val top = topReserve + ((availableHeight - side) / 2f).coerceAtLeast(0f)
        return ScannerViewfinder(left, top, left + side, top + side)
    }
}
