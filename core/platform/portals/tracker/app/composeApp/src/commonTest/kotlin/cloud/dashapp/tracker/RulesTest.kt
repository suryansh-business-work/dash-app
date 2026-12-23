package cloud.dashapp.tracker

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class RulesTest {
    @Test
    fun sha256AndPkceAreTheStandardOnes() {
        assertEquals("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855", Sha256.hex(ByteArray(0)))
        assertEquals("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad", Sha256.hex("abc".encodeToByteArray()))
        // Two blocks: the message fills the first one past the length field.
        assertEquals(
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
            Sha256.hex("abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq".encodeToByteArray()),
        )
        // RFC 7636, appendix B: the server checks the same pair.
        assertEquals("E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM", Ids.challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"))
        val verifier = Ids.verifier { ByteArray(it) { i -> i.toByte() } }
        assertEquals(64, verifier.length)
        assertTrue(verifier.all { it.isLetterOrDigit() || it == '-' || it == '_' })
        assertEquals("AAEC", Ids.base64(byteArrayOf(0, 1, 2)))
    }

    @Test
    fun idsAreVersionFourUuids() {
        val id = Ids.uuid { ByteArray(it) { 0xff.toByte() } }
        assertEquals("ffffffff-ffff-4fff-bfff-ffffffffffff", id)
        assertTrue(Regex("^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$").matches(Ids.uuid { ByteArray(it) }))
    }

    @Test
    fun formsSayWhatIsWrongUnderTheField() {
        assertEquals(emptyMap(), Forms.login(""))
        assertEquals(emptyMap(), Forms.login(" Acme-1 "))
        assertEquals(setOf("login"), Forms.login("a b").keys)
        assertEquals(setOf("name"), Forms.consent(" ", required = true).keys)
        assertEquals(emptyMap(), Forms.consent("", required = false))
        assertEquals(setOf("name"), Forms.consent("x".repeat(121), required = false).keys)
        assertEquals(emptyMap(), Forms.presence("Back at 2"))
        assertEquals(setOf("note"), Forms.presence("x".repeat(141)).keys)
        val statuses = listOf(Option("present", "Present"))
        assertEquals(setOf("status", "note"), Forms.attendance("away", "x".repeat(501), statuses).keys)
        assertEquals(emptyMap(), Forms.attendance("present", "", statuses))
        assertEquals(setOf("text"), Forms.message(" ").keys)
        assertEquals(setOf("text"), Forms.message("x".repeat(2001)).keys)
        assertEquals(emptyMap(), Forms.message("Hi"))
        assertEquals(emptyMap(), Forms.timeZone(""))
        assertEquals(emptyMap(), Forms.timeZone("America/Argentina/Buenos_Aires"))
        assertEquals(setOf("timeZone"), Forms.timeZone("not a zone").keys)
        val reasons = listOf(Option("meeting", "Meeting"))
        assertEquals(emptyMap(), Forms.claim("2026-09-20", "14:30", "45", "meeting", "Visit", TODAY, reasons))
        assertEquals(emptyMap(), Forms.claim("2026-09-20", "", "1", "meeting", "abc", "", reasons))
        assertEquals(
            setOf("day", "from", "minutes", "reason", "note"),
            Forms.claim("21/09/2026", "25:00", "0", "lunch", "ab", TODAY, reasons).keys,
        )
        assertEquals("Choose today or a day before.", Forms.claim("2026-09-22", "", "961", "meeting", "Visit", TODAY, reasons)["day"])
        assertEquals(setOf("day", "minutes"), Forms.claim("2026-09-22", "", "x", "meeting", "Visit", TODAY, reasons).keys)
    }

    @Test
    fun datesWithoutALibrary() {
        assertEquals("2026-09-01" to "2026-09-30", Dates.month(TODAY))
        assertEquals("2024-02-01" to "2024-02-29", Dates.month("2024-02-10"))
        assertEquals("2100-02-28", Dates.month("2100-02-01").second)
        assertEquals("2000-02-29", Dates.month("2000-02-01").second)
        assertEquals("2026-01-31", Dates.month("2026-01-05").second)
        assertEquals("2025-12-01", Dates.shift("2026-01-15", -1))
        assertEquals("2027-01-01", Dates.shift("2026-12-15", 1))
        assertEquals("2026-09-01", Dates.shift(TODAY, 0))
        assertEquals("7h 05m", Dates.hours(7 * 3_600_000L + 5 * 60_000L))
    }

    @Test
    fun aPhoneSaysWhatItRecordsAndWhatNot() {
        val android = Capabilities(background = true, screenshots = true, webcam = true)
        val iphone = Capabilities(background = false, screenshots = false, webcam = false)
        val asked = TrackerJson.decodeFromString(Settings.serializer(), SETTINGS)
        val lines = PhoneRecords.lines(android, asked).associateBy { it.id }
        assertTrue(lines.getValue("time").recorded && lines.getValue("screenshots").recorded && lines.getValue("webcam").recorded)
        assertFalse(lines.getValue("input").recorded || lines.getValue("apps").recorded)
        val blurred = asked.copy(screenshots = asked.screenshots.copy(blur = true))
        assertTrue(PhoneRecords.lines(android, blurred)[3].detail.endsWith("They are blurred first."))
        val off = asked.copy(screenshots = asked.screenshots.copy(perInterval = 0))
        assertEquals(listOf(false, false), PhoneRecords.lines(android, off).drop(3).map { it.recorded })
        assertEquals("Camera picture: switched off", PhoneRecords.lines(android, asked.copy(webcam = WebcamSettings())).last().title)
        assertEquals(listOf(false, false), PhoneRecords.lines(android, null).drop(3).map { it.recorded })
        val ios = PhoneRecords.lines(iphone, asked)
        assertEquals("Time worked, while the tracker is open", ios[0].title)
        assertTrue(ios.drop(1).none { it.recorded })
    }

    @Test
    fun answersAreReadAsTheServerSaysThem() {
        val p = DeviceApi.problem(422, """{"error":"Check the form.","code":"invalid","fields":{"note":"Write more.","n":1}}""")
        assertEquals(Res.Fail(422, "invalid", "Check the form.", mapOf("note" to "Write more.", "n" to "1")), p)
        assertFalse(p.retry || p.signedOut)
        assertEquals("Too many requests. The app tries again in a minute.", DeviceApi.problem(429, "").message)
        assertTrue(DeviceApi.problem(429, "").retry && DeviceApi.problem(503, "[]").retry && Res.Fail(0, "", "").retry)
        assertEquals("The tracker answered 500.", DeviceApi.problem(500, "<html>").message)
        assertTrue(DeviceApi.problem(401, """{"error":"Ended","code":"revoked"}""").signedOut)
        assertNull(p.orNull())
        assertEquals(1, Res.Ok(1).orNull())
    }
}
