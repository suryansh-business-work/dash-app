package cloud.dashapp.tracker

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

private const val T0 = 1_790_000_000_000L
private const val S = Recorder.SECOND
private const val M = Recorder.MINUTE

class RecorderTest {
    private var n = 0
    private val store = MemoryStore()
    private val settings = TrackerJson.decodeFromString(Settings.serializer(), SETTINGS)

    private fun recorder(s: Settings = settings) =
        Recorder(store, { "id${++n}" }, { it / 2 }).apply {
            apply(s, 0)
            shotsAllowed = true
        }

    /** Ticks every [step] from [from] to [to], in use or not. */
    private fun Recorder.run(
        from: Long,
        to: Long,
        inUse: Boolean,
        step: Long = 10 * S,
    ): List<Tick> {
        val ticks = mutableListOf<Tick>()
        var t = from + step
        while (t <= to) {
            ticks += tick(t, inUse)
            t += step
        }
        return ticks
    }

    @Test
    fun anIntervalCountsActiveAndIdleTimeAndAskForAScreenshotOnce() {
        val r = recorder()
        val s = r.start(T0, "p1", "t1", "Homepage")
        assertEquals(RecState.Recording, r.state)
        // Four minutes in use, then six out of use: past five minutes the whole quiet stretch is idle.
        val first = r.run(T0, T0 + 4 * M, inUse = true)
        assertEquals(4 * M, r.openActiveMs)
        val quiet = r.run(T0 + 4 * M, T0 + 10 * M, inUse = false)
        // The planned moment (half way, at five minutes) passed while the phone was out of use: skipped.
        assertTrue((first + quiet).none { it.shot })
        assertTrue(quiet.last().sync, "an interval closed and five minutes passed")
        val body = r.pending(T0 + 10 * M)!!
        assertEquals(listOf(s.id), body.sessions.map { it.id })
        val interval = body.intervals.single()
        assertEquals(listOf(4 * M, 6 * M, 0, 0), listOf(interval.activeMs, interval.idleMs, interval.keys.toLong(), interval.clicks.toLong()))
        assertEquals(T0 to T0 + 10 * M, interval.startedAt to interval.endedAt)
        // The next interval: in use at its shot moment.
        val next = r.run(T0 + 10 * M, T0 + 16 * M, inUse = true)
        assertEquals(1, next.count { it.shot })
        assertEquals(Waiting(intervals = 1), r.waiting)
    }

    @Test
    fun aShortQuietStretchIsActiveAndTheQueueSurvivesARestart() {
        val r = recorder()
        r.start(T0, null, null)
        r.run(T0, T0 + M, inUse = true)
        r.run(T0 + M, T0 + 2 * M, inUse = false)
        assertEquals(2 * M, r.openActiveMs, "quiet time below five minutes counts as active")
        r.tick(T0 + 2 * M + S, inUse = true)
        assertEquals(2 * M + S, r.openActiveMs)
        r.stop(T0 + 3 * M, "stopped")
        assertEquals(RecState.Stopped, r.state)
        assertEquals(0, r.openActiveMs)
        val again = Recorder(store, { "x" }, { 0 })
        val body = again.pending(T0 + 3 * M)!!
        assertEquals(listOf("stopped"), body.sessions.map { it.endReason })
        assertEquals(2 * M + S, body.intervals.single().activeMs, "time after the last tick is not counted")
        // Every answer is final: stored, duplicate and refused all leave the queue; the refused ones are told.
        val refused =
            again.settle(
                SyncAnswer(
                    sessions = listOf(ItemStatus(body.sessions[0].id, "duplicate")),
                    intervals = listOf(ItemStatus(body.intervals[0].id, "refused", "overlap", "Already recorded.")),
                ),
            )
        assertEquals(listOf("overlap"), refused.map { it.code })
        assertFalse(again.hasWaiting)
        assertNull(again.pending(T0))
        store[SecureStore.OUTBOX] = "{broken"
        assertFalse(Recorder(store, { "x" }, { 0 }).hasWaiting)
        store[SecureStore.OUTBOX] = "[]"
        assertFalse(Recorder(store, { "x" }, { 0 }).hasWaiting)
    }

    @Test
    fun aSessionSentOpenStaysQueuedWithItsEnd() {
        val r = recorder()
        val s = r.start(T0, "p1", null)
        val sent = r.pending(T0)!!
        r.stop(T0 + M, "stopped")
        r.settle(SyncAnswer(sessions = listOf(ItemStatus(s.id, "stored"))))
        assertEquals(listOf(T0 + M), r.pending(T0 + M)!!.sessions.map { it.endedAt })
        assertEquals(null, sent.sessions.single().endedAt)
    }

    @Test
    fun longQuietPausesAndResumeGoesOnWithTheSameProject() {
        val r = recorder()
        r.start(T0, "p1", "t1")
        val ticks = r.run(T0, T0 + 20 * M, inUse = false, step = M)
        assertTrue(ticks.any { it.autoPaused })
        assertEquals(RecState.Paused to "idle", r.state to r.pauseReason)
        assertEquals(Tick(), r.tick(T0 + 21 * M, inUse = true), "nothing counts while paused")
        r.pause(T0 + 21 * M, "presence")
        assertTrue(r.resume(T0 + 22 * M))
        assertEquals(RecState.Recording, r.state)
        assertEquals("p1" to "t1", r.session!!.project to r.session!!.task)
        assertFalse(r.resume(T0 + 22 * M), "only a paused session resumes")
        r.start(T0 + 23 * M, "p2", null)
        val sessions = r.pending(T0 + 23 * M)!!.sessions
        assertEquals(listOf("idle", "switched", null), sessions.map { it.endReason })
        r.clear()
        assertFalse(r.hasWaiting)
        assertEquals(RecState.Stopped, r.state)
        assertFalse(Recorder(store, { "x" }, { 0 }).resume(T0))
    }

    @Test
    fun theEndOfTheDayClosesAnIntervalAndRandomMomentsAreUsed() {
        val random = settings.copy(screenshots = settings.screenshots.copy(random = true, perInterval = 2), syncMinutes = 60)
        val r = recorder(random)
        r.apply(random, T0 + 3 * M)
        r.start(T0, null, null)
        // Random moments: both at half the interval (the fake random answers bound / 2).
        // The day ended at three minutes: a new interval with new moments, both at eight minutes.
        val ticks = r.run(T0, T0 + 9 * M, inUse = true, step = 30 * S)
        assertEquals(2, ticks.count { it.shot }, "two moments due at once give one shot each tick")
        assertFalse(ticks.any { it.sync }, "sync waits for syncMinutes")
        val intervals = r.pending(T0 + 9 * M)!!.intervals
        assertEquals(T0 + 3 * M, intervals.first().endedAt)
        r.pause(T0 + 10 * M, "offline")
        r.pause(T0 + 10 * M, "offline")
        r.stop(T0 + 11 * M, "stopped")
        r.stop(T0 + 11 * M, "stopped")
        val none = Recorder(MemoryStore(), { "y" }, { 0 })
        none.pause(T0, "idle")
        assertEquals(RecState.Stopped, none.state)
        val noShots = recorder(settings.copy(intervalMinutes = 0)).apply { shotsAllowed = false }
        noShots.start(T0, null, null)
        assertTrue(noShots.run(T0, T0 + 2 * M, inUse = true).none { it.shot })
    }
}
