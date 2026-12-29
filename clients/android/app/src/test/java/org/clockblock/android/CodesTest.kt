package org.clockblock.android

import com.google.zxing.BarcodeFormat
import com.google.zxing.MultiFormatWriter
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class CodesTest {
    /** A code as a camera sees it: grey on grey, somewhere in a larger picture. */
    private fun picture(text: String, format: BarcodeFormat, sideways: Boolean = false): Triple<ByteArray, Int, Int> {
        val (w, h) = 640 to 480
        val code = MultiFormatWriter().encode(text, format, 300, 200)
        val light = ByteArray(w * h) { 190.toByte() }
        for (y in 0 until code.height) for (x in 0 until code.width) {
            val (px, py) = if (sideways) 150 + y to 100 + x else 150 + x to 100 + y
            if (code[x, y]) light[py * w + px] = 60
        }
        return Triple(light, w, h)
    }

    @Test
    fun codesAndBarcodesAreRead() {
        for ((text, format) in listOf(
            "https://example.org/kitchen" to BarcodeFormat.QR_CODE,
            "4006381333931" to BarcodeFormat.EAN_13,
            "shelf 12" to BarcodeFormat.CODE_128,
        )) {
            val (light, w, h) = picture(text, format)
            assertEquals(text, Codes.read(light, w, h))
        }
    }

    @Test
    fun aPhoneHeldUprightSeesThemSideways() {
        val (light, w, h) = picture("4006381333931", BarcodeFormat.EAN_13, sideways = true)
        assertEquals("4006381333931", Codes.read(light, w, h, 90))
        assertEquals("4006381333931", Codes.read(light, w, h, 270))
    }

    @Test
    fun anAmericanBarcodeReadsAsOnOtherPhones() {
        val (light, w, h) = picture("012345678905", BarcodeFormat.UPC_A)
        assertEquals("0012345678905", Codes.read(light, w, h))
    }

    @Test
    fun nothingToRead() {
        assertNull(Codes.read(ByteArray(640 * 480) { 100 }, 640, 480))
    }
}
