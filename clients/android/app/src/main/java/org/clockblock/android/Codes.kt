// Reading QR codes and barcodes for pauses (ADR 0048), with ZXing.

package org.clockblock.android

import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.MultiFormatReader
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer

object Codes {
    private val reader = MultiFormatReader().apply {
        setHints(
            mapOf(
                DecodeHintType.TRY_HARDER to true,
                DecodeHintType.POSSIBLE_FORMATS to listOf(
                    BarcodeFormat.QR_CODE, BarcodeFormat.DATA_MATRIX, BarcodeFormat.AZTEC,
                    BarcodeFormat.EAN_13, BarcodeFormat.EAN_8, BarcodeFormat.UPC_A, BarcodeFormat.CODE_128,
                ),
            ),
        )
    }

    /** What the code in a picture says. `light` is one byte for each pixel; `turned` is how far the picture is from upright. */
    @Synchronized
    fun read(light: ByteArray, width: Int, height: Int, turned: Int = 0): String? {
        // Barcodes are read along a line: across the picture as it is seen.
        val sideways = turned == 90 || turned == 270
        val pixels = if (sideways) turn(light, width, height) else light
        val (w, h) = if (sideways) height to width else width to height
        val source = PlanarYUVLuminanceSource(pixels, w, h, 0, 0, w, h, false)
        return try {
            val r = reader.decodeWithState(BinaryBitmap(HybridBinarizer(source)))
            // The same barcode by its two names: as iPhones read it.
            if (r.barcodeFormat == BarcodeFormat.UPC_A) "0" + r.text else r.text
        } catch (_: ReaderException) {
            null
        } finally {
            reader.reset()
        }
    }

    /** By a quarter. Which way doesn't matter: codes are read upside down too. */
    private fun turn(light: ByteArray, width: Int, height: Int): ByteArray {
        val out = ByteArray(width * height)
        for (y in 0 until height) {
            for (x in 0 until width) out[x * height + height - 1 - y] = light[y * width + x]
        }
        return out
    }
}
