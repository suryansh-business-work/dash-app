package cloud.dashapp.sdui

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull

class QrTest {
    private fun print(code: List<BooleanArray>?): Long =
        assertNotNull(code).fold(17u) { h, row -> row.fold(h) { n, dark -> n * 31u + (if (dark) 8u else 7u) } }.toLong()

    private fun address(n: Int) = "https://m.example.com/api/r/acme/".padEnd(33, ' ').plus("ab9-zQ".repeat(60)).take(n)

    /** Fingerprints of the web's test (`ui/src/kit/qr.test.tsx`), made by the `qrcode` package; the last three were read back with ZXing. */
    @Test
    fun makesTheSameCodeAsTheWebForEverySize() {
        val reference =
            mapOf(
                5 to 1212483480L,
                15 to 2802461226L,
                40 to 3957100930L,
                60 to 3883695358L,
                80 to 3161321926L,
                100 to 1764631753L,
                120 to 1759426455L,
                150 to 2371582705L,
                179 to 2942184203L,
                213 to 747832063L,
            )
        assertEquals(reference, reference.mapValues { print(Qr.encode(address(it.key))) })
    }

    @Test
    fun growsWithTheTextUntilItIsTooLong() {
        assertEquals(listOf(21, 57, 61, 65, 69, 69), listOf(0, 213, 214, 252, 300, 331).map { Qr.encode("a".repeat(it))?.size })
        assertNull(Qr.encode("a".repeat(332)))
        assertNull(Qr.encode("क".repeat(111)), "bytes count, not letters")
    }

    @Test
    fun everyMaskGivesAnotherCodeOfTheSameText() {
        val all = (0..7).map { print(Qr.encode("SKU-1", it..it)) }
        assertEquals(8, all.toSet().size)
        assertEquals(true, print(Qr.encode("SKU-1")) in all)
    }
}
