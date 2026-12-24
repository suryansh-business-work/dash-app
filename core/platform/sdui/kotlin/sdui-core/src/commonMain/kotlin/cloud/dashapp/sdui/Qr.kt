package cloud.dashapp.sdui

import kotlin.math.abs
import kotlin.math.max

/**
 * QR codes (ISO/IEC 18004): bytes, medium error correction, versions 1 to 13 (up to 331 bytes). The same code as
 * `core/platform/ui/src/kit/qr.ts` makes for the web.
 */
object Qr {
    /** Per version: error correction bytes of a block, and the number of blocks. */
    private val BLOCKS =
        listOf(10 to 1, 16 to 1, 26 to 1, 18 to 2, 24 to 2, 16 to 4, 18 to 4, 22 to 4, 22 to 5, 26 to 5, 30 to 5, 22 to 8, 22 to 9)

    /** Every byte of a version, data and error correction. */
    private val TOTAL = intArrayOf(26, 44, 70, 100, 134, 172, 196, 242, 292, 346, 404, 466, 532)

    /** From this version on the length takes two bytes. */
    private const val LONG = 10

    /** From this version on the code also says its version. */
    private const val NAMED = 7
    private const val BYTE = 8
    private val MASKS = 0..7

    private fun room(version: Int): Int = BLOCKS[version - 1].let { (ecc, count) -> TOTAL[version - 1] - ecc * count }

    /** The squares of the code, row by row; true is dark. Null when the text is too long. */
    fun encode(text: String): List<BooleanArray>? = encode(text, MASKS)

    /** With the mask of [masks] that is the easiest to read. */
    internal fun encode(
        text: String,
        masks: IntRange,
    ): List<BooleanArray>? {
        val bytes = text.encodeToByteArray()
        val version = (1..TOTAL.size).firstOrNull { bytes.size + (if (it < LONG) 2 else 3) <= room(it) } ?: return null
        val words = woven(data(bytes, version), version)
        return masks.map { Grid(version).drawn(words, it) }.minBy(::penalty)
    }

    /** Header, text and padding. */
    private fun data(
        bytes: ByteArray,
        version: Int,
    ): IntArray {
        val bits = ArrayList<Boolean>()

        fun add(
            value: Int,
            count: Int,
        ) = (count - 1 downTo 0).forEach { bits += bit(value, it) }
        add(4, 4)
        add(bytes.size, if (version < LONG) BYTE else 2 * BYTE)
        bytes.forEach { add(it.toInt(), BYTE) }
        add(0, 4)
        return IntArray(room(version)) { i ->
            when {
                i * BYTE < bits.size -> (0 until BYTE).fold(0) { n, b -> n * 2 + (if (bits[i * BYTE + b]) 1 else 0) }
                (i - bits.size / BYTE) % 2 == 0 -> 0xEC
                else -> 0x11
            }
        }
    }

    /** The data in blocks with their error correction, one byte of each in turn. */
    private fun woven(
        data: IntArray,
        version: Int,
    ): List<Int> {
        val (ecc, count) = BLOCKS[version - 1]
        val short = data.size / count
        val by = divisor(ecc)
        var at = 0
        val blocks =
            List(count) { i ->
                val size = short + if (i >= count - data.size % count) 1 else 0
                data.slice(at until at + size).also { at += size }
            }
        val checks = blocks.map { remainder(it, by) }
        return (0..short).flatMap { i -> blocks.mapNotNull { it.getOrNull(i) } } + (0 until ecc).flatMap { i -> checks.map { it[i] } }
    }

    /** Multiplies in the field the error correction counts in. */
    private fun times(
        a: Int,
        b: Int,
    ): Int = (BYTE - 1 downTo 0).fold(0) { z, i -> (z shl 1) xor ((z ushr 7) * 0x11D) xor (if (bit(b, i)) a else 0) }

    private fun divisor(degree: Int): IntArray {
        val out = IntArray(degree).also { it[degree - 1] = 1 }
        var root = 1
        repeat(degree) {
            for (j in out.indices) out[j] = times(out[j], root) xor (out.getOrNull(j + 1) ?: 0)
            root = times(root, 2)
        }
        return out
    }

    private fun remainder(
        data: List<Int>,
        by: IntArray,
    ): List<Int> =
        data.fold(List(by.size) { 0 }) { rest, b ->
            val factor = b xor rest[0]
            by.mapIndexed { i, c -> (rest.getOrNull(i + 1) ?: 0) xor times(c, factor) }
        }

    internal fun bit(
        value: Int,
        i: Int,
    ): Boolean = (value ushr i) and 1 == 1

    /** How hard a pattern is to read: long runs, squares of one colour, finder look-alikes, and too dark or too light. */
    private fun penalty(m: List<BooleanArray>): Int {
        val n = m.size
        var score = 0
        (m + m.indices.map { x -> BooleanArray(n) { m[it][x] } }).forEach { line ->
            var run = 0
            line.forEachIndexed { i, c ->
                run = if (i > 0 && c == line[i - 1]) run + 1 else 1
                if (run == 5) score += 3 else if (run > 5) score++
            }
            val text = line.joinToString("") { if (it) "1" else "0" }
            score += 40 * text.indices.count { text.startsWith("10111010000", it) || text.startsWith("00001011101", it) }
        }
        for (y in 1 until n) {
            for (x in 1 until n) if (m[y][x] == m[y][x - 1] && m[y][x] == m[y - 1][x] && m[y][x] == m[y - 1][x - 1]) score += 3
        }
        // Whole steps of 5% away from half dark.
        return score + abs(m.sumOf { row -> row.count { it } } * 20 - n * n * 10) / (n * n) * 10
    }

    /** The code while it is drawn: the squares, and which of them are not data. */
    private class Grid(
        private val version: Int,
    ) {
        private val n = 17 + 4 * version
        private val m = List(n) { BooleanArray(n) }
        private val fixed = List(n) { BooleanArray(n) }

        fun drawn(
            words: List<Int>,
            mask: Int,
        ): List<BooleanArray> {
            frame()
            format(mask)
            if (version >= NAMED) name()
            data(words, mask)
            return m
        }

        private fun set(
            x: Int,
            y: Int,
            dark: Boolean,
        ) {
            if (x !in 0 until n || y !in 0 until n) return
            m[y][x] = dark
            fixed[y][x] = true
        }

        private fun square(
            cx: Int,
            cy: Int,
            r: Int,
            vararg light: Int,
        ) {
            for (y in -r..r) for (x in -r..r) set(cx + x, cy + y, max(abs(x), abs(y)) !in light)
        }

        /** The timing lines, the three finders and the small squares that keep the lines straight. */
        private fun frame() {
            for (i in 0 until n) {
                set(6, i, i % 2 == 0)
                set(i, 6, i % 2 == 0)
            }
            listOf(3 to 3, n - 4 to 3, 3 to n - 4).forEach { (x, y) -> square(x, y, 4, 2, 4) }
            val last = n - 7
            val centres = if (version == 1) emptyList() else if (version < NAMED) listOf(6, last) else listOf(6, (6 + last) / 4 * 2, last)
            centres.forEach { x ->
                centres.forEach { y -> if (listOf(x, y) !in listOf(listOf(6, 6), listOf(6, last), listOf(last, 6))) square(x, y, 2, 1) }
            }
        }

        /** [value] with the check bits of [by], which has [degree] of them. */
        private fun checked(
            value: Int,
            degree: Int,
            by: Int,
        ): Int = (value shl degree) or (0 until degree).fold(value) { rest, _ -> (rest shl 1) xor ((rest ushr (degree - 1)) * by) }

        private fun format(mask: Int) {
            // Medium error correction is 0, in front of the mask.
            val bits = checked(mask, 10, 0x537) xor 0x5412
            for (i in 0 until 15) {
                val dark = bit(bits, i)
                set(if (i < 8) 8 else if (i == 8) 7 else 14 - i, if (i < 6) i else if (i < 8) i + 1 else 8, dark)
                if (i < 8) set(n - 1 - i, 8, dark) else set(8, n - 15 + i, dark)
            }
            set(8, n - 8, true)
        }

        private fun name() {
            val bits = checked(version, 12, 0x1F25)
            for (i in 0 until 18) {
                set(n - 11 + i % 3, i / 3, bit(bits, i))
                set(i / 3, n - 11 + i % 3, bit(bits, i))
            }
        }

        /** The bytes in pairs of columns from the right, up and down in turn. */
        private fun data(
            words: List<Int>,
            mask: Int,
        ) {
            var at = 0
            for (pair in (n - 1) / 2 - 1 downTo 0) {
                val right = 2 * pair + if (pair < 3) 1 else 2
                for (step in 0 until n) {
                    val y = if ((right + 1) and 2 == 0) n - 1 - step else step
                    for (x in listOf(right, right - 1)) {
                        if (fixed[y][x]) continue
                        val dark = words.getOrNull(at / BYTE)?.let { bit(it, BYTE - 1 - at % BYTE) } ?: false
                        m[y][x] = dark != flips(mask, x, y)
                        at++
                    }
                }
            }
        }

        private fun flips(
            mask: Int,
            x: Int,
            y: Int,
        ): Boolean =
            when (mask) {
                0 -> (x + y) % 2
                1 -> y % 2
                2 -> x % 3
                3 -> (x + y) % 3
                4 -> (x / 3 + y / 2) % 2
                5 -> x * y % 2 + x * y % 3
                6 -> (x * y % 2 + x * y % 3) % 2
                else -> ((x + y) % 2 + x * y % 3) % 2
            } == 0
    }
}
