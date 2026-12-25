package cloud.dashapp.sdui.compose

import androidx.compose.ui.geometry.Offset
import kotlin.math.ceil
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.roundToInt

/** Black strokes on white as a small PNG. Written here because phones share no way to write one. */
internal object Ink {
    private const val WIDTH = 480
    private const val TALLEST = 480
    private const val BYTE = 8
    private const val WHITE = 0xFF
    private const val TOP_BIT = 0x80
    private const val CRC_POLYNOMIAL = 0xEDB88320.toInt()
    private const val ADLER = 65521
    private val SIGNATURE = byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A)

    /** Draws [strokes] made on a pad of [width] by [height]. */
    fun png(
        strokes: List<List<Offset>>,
        width: Int,
        height: Int,
    ): ByteArray {
        val scale = WIDTH.toFloat() / max(width, 1)
        val rows = (height * scale).roundToInt().coerceIn(1, TALLEST)
        // One bit a pixel, each line behind a byte that says "not filtered".
        val line = 1 + WIDTH / BYTE
        val pixels = ByteArray(line * rows) { if (it % line == 0) 0 else WHITE.toByte() }

        fun dot(
            x: Int,
            y: Int,
        ) {
            if (x !in 0 until WIDTH || y !in 0 until rows) return
            val at = y * line + 1 + x / BYTE
            pixels[at] = (pixels[at].toInt() and (TOP_BIT shr (x % BYTE)).inv()).toByte()
        }
        strokes.forEach { stroke ->
            (stroke.take(1) + stroke).zipWithNext { a, b ->
                val steps = max(1, ceil(hypot(b.x - a.x, b.y - a.y) * scale).toInt())
                for (i in 0..steps) {
                    val x = ((a.x + (b.x - a.x) * i / steps) * scale).roundToInt()
                    val y = ((a.y + (b.y - a.y) * i / steps) * scale).roundToInt()
                    for (dx in -1..1) for (dy in -1..1) dot(x + dx, y + dy)
                }
            }
        }
        // Width, height, 1 bit, grey, and the only methods there are.
        val head = int(WIDTH) + int(rows) + byteArrayOf(1, 0, 0, 0, 0)
        return SIGNATURE + chunk("IHDR", head) + chunk("IDAT", stored(pixels)) + chunk("IEND", ByteArray(0))
    }

    private fun int(v: Int): ByteArray = ByteArray(Int.SIZE_BYTES) { (v ushr (BYTE * (Int.SIZE_BYTES - 1 - it))).toByte() }

    private fun chunk(
        type: String,
        data: ByteArray,
    ): ByteArray {
        val body = type.encodeToByteArray() + data
        return int(data.size) + body + int(crc(body))
    }

    private fun crc(data: ByteArray): Int {
        var c = -1
        data.forEach { b ->
            c = c xor (b.toInt() and WHITE)
            repeat(BYTE) { c = if (c and 1 != 0) (c ushr 1) xor CRC_POLYNOMIAL else c ushr 1 }
        }
        return c.inv()
    }

    /** A zlib stream of one block that is not compressed; the picture is always smaller than the 64 KB of a block. */
    private fun stored(data: ByteArray): ByteArray {
        val size = data.size
        var a = 1
        var b = 0
        data.forEach {
            a = (a + (it.toInt() and WHITE)) % ADLER
            b = (b + a) % ADLER
        }
        val sizes = byteArrayOf(size.toByte(), (size shr BYTE).toByte(), size.inv().toByte(), (size.inv() shr BYTE).toByte())
        return byteArrayOf(0x78, 0x01, 0x01) + sizes + data + int((b shl Short.SIZE_BITS) or a)
    }
}
