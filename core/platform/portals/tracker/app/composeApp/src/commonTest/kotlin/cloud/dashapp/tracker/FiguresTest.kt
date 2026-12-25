package cloud.dashapp.tracker

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

private const val HOUR = 3_600_000L

class FiguresTest {
    @Test
    fun daysAreCountedOverMonthsYearsAndLeapDays() {
        assertEquals(0, Calendar.number("1970-01-01"))
        listOf("1970-01-01", "1999-12-31", "2000-02-29", "2026-09-21", "2028-02-29", "2100-03-01").forEach {
            assertEquals(it, Calendar.day(Calendar.number(it)))
        }
        assertEquals("2028-02-29", Calendar.plus("2028-02-28", 1))
        assertEquals("2026-12-31", Calendar.plus("2027-01-01", -1))
        assertEquals(0, Calendar.weekday("2026-09-21"))
        assertEquals("Mon 21 Sep", Calendar.label("2026-09-21"))
        assertEquals("Sep 2026", Calendar.monthLabel("2026-09-01"))
        val weeks = Calendar.weeks("2026-09-15")
        assertEquals(listOf(null, "2026-09-01"), weeks.first().take(2))
        assertEquals(30, weeks.flatten().count { it != null })
        assertTrue(weeks.all { it.size == 7 })
        assertEquals("19:43", Calendar.clock(1_790_000_000_000, 19_800_000))
    }

    @Test
    fun theLastDaysStandBesideTheDaysBefore() {
        val days =
            (0 until 14).map { i ->
                val day = Calendar.plus(TODAY, i - 13)
                val worked = if (i < 7) HOUR else 2 * HOUR
                DayTotals(day, "short", targetMs = 8 * HOUR, activeMs = worked, workedMs = if (i == 13) 0 else worked, idleMs = HOUR, activity = 50)
            }
        val o = Figures.overview(days, TODAY, Figures.WEEK)
        assertEquals(listOf(12 * HOUR, 56 * HOUR, 7 * HOUR, 7 * HOUR), listOf(o.workedMs, o.targetMs, o.idleMs, o.beforeMs))
        assertEquals(listOf(71, 6, 66), listOf(o.change, o.present, o.activity))
        assertEquals(2 * HOUR, o.averageMs)
        val none = Figures.overview(emptyList(), TODAY, Figures.MONTH)
        assertNull(none.change)
        assertNull(none.activity)
        assertEquals(0, none.averageMs)
        assertEquals("21", Figures.hourBars(days).last().label)
        assertEquals("Sun 20 Sep 2h 00m", Figures.hourBars(days)[12].spoken)
        assertEquals("Mon 21 Sep no work", Figures.activityBars(listOf(DayTotals(TODAY))).single().spoken)
        assertEquals(50, Figures.activityBars(days).first().value)
    }

    @Test
    fun aSessionIsSpreadOverItsHours() {
        // 09:30 to 11:30 in a zone half an hour ahead, with one hour of active time.
        val offset = HOUR / 2
        val start = 20_000L * Calendar.DAY_MS + 9 * HOUR
        val s = DaySession("s", start, start + 2 * HOUR, activeMs = HOUR)
        val bars = Figures.dayBars(listOf(s), 0, offset)
        assertEquals("09", bars.first().label)
        assertEquals(8, bars.size, "a short day still shows a few hours")
        assertEquals(listOf(HOUR / 4, HOUR / 2, HOUR / 4), bars.take(3).map { it.value })
        assertEquals("10:00 0h 30m", bars[1].spoken)
        val open = DaySession("o", start, null, activeMs = HOUR)
        assertEquals(HOUR, Figures.dayBars(listOf(open), start + 4 * HOUR, offset).sumOf { it.value })
        assertTrue(Figures.dayBars(listOf(open), start, offset).isEmpty())
    }

    @Test
    fun theDaysBecomeATable() {
        val csv = Figures.csv(listOf(DayTotals("2026-09-20", "holiday", name = "=Founders, \"day\"", workedMs = HOUR / 3)))
        val lines = csv.trim().lines()
        assertTrue(lines[0].startsWith("Day,Status,Name,Worked hours"))
        assertEquals("2026-09-20,holiday,\"'=Founders, \"\"day\"\"\",0.33,0.00,0.00,0.00,0.00,", lines[1])
        assertEquals(listOf(0.5f, 1f, 1f, 0f), listOf(1L to 2L, 3L to 2L, 1L to 0L, 0L to 0L).map { Figures.progress(it.first, it.second) })
    }

    @Test
    fun theRulesAreSentences() {
        val asked = TrackerJson.decodeFromString(Settings.serializer(), SETTINGS)
        val lines = Rules.lines(asked)
        assertTrue("1 screenshot every 10 minutes." in lines, lines.toString())
        assertTrue("Without any use you count as idle after 5 minutes." in lines)
        assertTrue("Your place is not noted while you record." in lines)
        assertTrue("Time away can be asked for up to 30 days back." in lines)
        val other =
            Settings(
                screenshots = ScreenshotSettings(perInterval = 2, blur = true),
                idle = IdleSettings(afterSeconds = 90, pauseMinutes = 0),
                location = LocationSettings(enabled = true),
            )
        val rest = Rules.lines(other)
        assertTrue("2 screenshots every 10 minutes, blurred." in rest)
        assertTrue("Without any use you count as idle after 90 seconds." in rest)
        assertTrue(rest.any { it.startsWith("While you record, your place is noted at most every 15 minutes") })
        assertTrue("No screenshots are taken." in Rules.lines(Settings()))
    }
}
