package cloud.dashapp.tracker

import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException

/** What the recorder is doing; [wire] is the heartbeat's `state`. */
enum class RecState(
    val wire: String,
) {
    Stopped("stopped"),
    Recording("recording"),
    Paused("paused"),
}

/** Sessions and intervals not yet answered by the server, kept in the store so nothing recorded offline is lost. */
@Serializable
data class Outbox(
    val sessions: List<SessionItem> = emptyList(),
    val intervals: List<IntervalItem> = emptyList(),
)

/** What one tick asks the app to do next. */
data class Tick(
    /** A screenshot is due now (only ever while recording and the phone is in use). */
    val shot: Boolean = false,
    /** An interval closed and `syncMinutes` passed: send what is waiting. */
    val sync: Boolean = false,
    /** The phone was out of use for `idle.pauseMinutes`: the session ended and recording paused. */
    val autoPaused: Boolean = false,
    /** A minute from now recording pauses by itself, unless the phone is used. */
    val pauseSoon: Boolean = false,
)

/**
 * The phone's tracking engine, the counterpart of the desktop app's: sessions on a project and task, intervals of
 * active and idle time, the moments for screenshots and the queue of what is still to send. Plain logic driven by
 * [tick] with the time and whether the phone is in use, so every rule is unit-tested.
 *
 * A phone has no keys or mouse: "in use" is the screen on and unlocked (Android) or the app in front (iOS). Time out of
 * use counts as active until `idle.afterSeconds` pass; then the whole quiet stretch, from its beginning, is idle.
 */
@Suppress("TooManyFunctions")
class Recorder(
    private val store: SecureStore,
    private val newId: () -> String,
    /** A random whole number from 0 until the bound, for screenshot moments. */
    private val random: (Int) -> Int,
) {
    var state = RecState.Stopped
        private set

    /** Why recording paused: `you`, `idle`, `presence`, `offline` or `schedule`; null unless paused. */
    var pauseReason: String? = null
        private set

    /** The open session (also while paused: resuming starts a new one on the same project and task). */
    var session: SessionItem? = null
        private set

    var settings = Settings()
        private set

    /** Whether screenshots may be taken in this session (the workspace asks for them and the person allowed them). */
    var shotsAllowed = false

    private var dayEndsAt = 0L
    private var intervalStart = 0L
    private var lastTick = 0L
    private var activeMs = 0L
    private var idleMs = 0L
    private var quietMs = 0L

    /** The whole current stretch out of use, across intervals: it decides idle and the automatic pause. */
    private var quietRun = 0L
    private var lastSync = 0L
    private val shotTimes = mutableListOf<Long>()
    private var sent = emptySet<SessionItem>()
    private var outbox = load()

    /** Active time of the open interval, for the live figure on the dashboard. */
    val openActiveMs: Long get() = if (state == RecState.Recording) activeMs + (if (quietRun < afterMs) quietMs else 0) else 0

    /** Items still to send (the heartbeat's `waiting`). */
    val waiting: Waiting get() = Waiting(intervals = outbox.intervals.size)

    val hasWaiting: Boolean get() = outbox.sessions.isNotEmpty() || outbox.intervals.isNotEmpty()

    private val afterMs get() = settings.idle.afterSeconds * SECOND
    private val intervalMs get() = settings.intervalMinutes.coerceIn(1, MAX_INTERVAL_MINUTES) * MINUTE

    /** New settings count from the next interval on; the end of the person's day closes an interval too. */
    fun apply(
        settings: Settings,
        dayEndsAt: Long,
    ) {
        this.settings = settings
        this.dayEndsAt = dayEndsAt
    }

    /** Starts a session on [project] and [task] (null: none). */
    fun start(
        now: Long,
        project: String?,
        task: String?,
        note: String? = null,
    ): SessionItem {
        if (state == RecState.Recording) stop(now, "switched")
        val s = SessionItem(id = newId(), startedAt = now, project = project, task = task, note = note?.takeIf { it.isNotBlank() })
        session = s
        state = RecState.Recording
        quietRun = 0
        if (lastSync == 0L) lastSync = now
        pauseReason = null
        openInterval(now)
        queue(s)
        return s
    }

    /** Ends the session with [reason] (`stopped`, `switched`, `idle`, `schedule`, `quit`, `sleep`, `other`). */
    fun stop(
        now: Long,
        reason: String,
    ) {
        val s = session ?: return
        if (state == RecState.Recording) {
            closeInterval(now)
            queue(s.copy(endedAt = now, endReason = reason))
        }
        state = RecState.Stopped
        pauseReason = null
        session = null
        shotTimes.clear()
    }

    /** Ends the session but remembers its project and task, so [resume] goes on with them. */
    fun pause(
        now: Long,
        why: String,
        reason: String = "other",
    ) {
        val s = session ?: return
        if (state == RecState.Recording) {
            closeInterval(now)
            queue(s.copy(endedAt = now, endReason = reason))
        }
        state = RecState.Paused
        pauseReason = why
        shotTimes.clear()
    }

    /** Starts a new session on the paused one's project and task; false when nothing was paused. */
    fun resume(now: Long): Boolean {
        val s = session ?: return false
        if (state != RecState.Paused) return false
        start(now, s.project, s.task, s.note)
        return true
    }

    /** Counts the time since the last tick. Call it about once a second while the app runs. */
    fun tick(
        now: Long,
        inUse: Boolean,
    ): Tick {
        if (state != RecState.Recording) return Tick()
        val dt = (now - lastTick).coerceAtLeast(0)
        lastTick = now
        if (inUse) {
            foldQuiet()
            quietRun = 0
            activeMs += dt
        } else {
            quietMs += dt
            quietRun += dt
        }
        val pauseMs = settings.idle.pauseMinutes * MINUTE
        if (pauseMs > 0 && quietRun >= maxOf(afterMs, pauseMs)) {
            pause(now, "idle", "idle")
            return Tick(sync = true, autoPaused = true)
        }
        val left = maxOf(afterMs, pauseMs) - quietRun
        val soon = pauseMs > 0 && !inUse && left <= MINUTE && left + dt > MINUTE
        var shot = false
        if (shotTimes.isNotEmpty() && shotTimes.first() <= now) {
            shotTimes.removeAt(0)
            // Never while the phone is out of use: that moment is simply skipped.
            shot = inUse && shotsAllowed
        }
        val dayOver = dayEndsAt in (intervalStart + 1)..now
        if (now - intervalStart >= intervalMs || dayOver) {
            closeInterval(if (dayOver) dayEndsAt else now)
            openInterval(if (dayOver) dayEndsAt else now)
            if (now - lastSync >= settings.syncMinutes * MINUTE) return Tick(shot = shot, sync = true, pauseSoon = soon)
        }
        return Tick(shot = shot, pauseSoon = soon)
    }

    /** What to send now (at most 50 sessions and 200 intervals), or null when nothing waits. */
    fun pending(now: Long): SyncBody? {
        if (!hasWaiting) return null
        lastSync = now
        sent = outbox.sessions.take(MAX_SESSIONS).toSet()
        return SyncBody(clientNow = now, sessions = sent.toList(), intervals = outbox.intervals.take(MAX_INTERVALS))
    }

    /** Every answer (stored, duplicate or refused) is final: those items leave the queue. Returns the refused ones. */
    fun settle(answer: SyncAnswer): List<ItemStatus> {
        val done = (answer.sessions + answer.intervals).map { it.id }.toSet()
        outbox =
            Outbox(
                // A session sent while open and ended since then stays queued with its end: only the copy sent leaves.
                sessions = outbox.sessions.filterNot { it.id in done && it in sent },
                intervals = outbox.intervals.filterNot { it.id in done },
            )
        save()
        return (answer.sessions + answer.intervals).filter { it.status == "refused" }
    }

    /** Drops everything waiting (a different person signed in). */
    fun clear() {
        stop(lastTick, "quit")
        outbox = Outbox()
        save()
    }

    private fun openInterval(now: Long) {
        intervalStart = now
        lastTick = now
        activeMs = 0
        idleMs = 0
        planShots(now)
    }

    private fun foldQuiet() {
        if (quietRun >= afterMs) idleMs += quietMs else activeMs += quietMs
        quietMs = 0
    }

    private fun closeInterval(end: Long) {
        val s = session ?: return
        foldQuiet()
        val length = end - intervalStart
        if (length > 0) {
            val active = activeMs.coerceAtMost(length)
            val idle = idleMs.coerceAtMost(length - active)
            outbox =
                outbox.copy(
                    intervals = outbox.intervals + IntervalItem(newId(), s.id, intervalStart, end, active, idle),
                )
            save()
        }
        activeMs = 0
        idleMs = 0
    }

    private fun planShots(start: Long) {
        shotTimes.clear()
        val n = settings.screenshots.perInterval
        if (!shotsAllowed || n <= 0) return
        val length = intervalMs.toInt()
        val times =
            List(n) { i ->
                start + if (settings.screenshots.random) random(length).toLong() else length.toLong() * (i + 1) / (n + 1)
            }
        shotTimes += times.sorted()
    }

    /** Adds the session, or replaces the queued copy of the same id. */
    private fun queue(s: SessionItem) {
        outbox = outbox.copy(sessions = outbox.sessions.filterNot { it.id == s.id } + s)
        save()
    }

    private fun load(): Outbox =
        try {
            store[SecureStore.OUTBOX]?.let { TrackerJson.decodeFromString(Outbox.serializer(), it) } ?: Outbox()
        } catch (_: SerializationException) {
            Outbox()
        } catch (_: IllegalArgumentException) {
            Outbox()
        }

    private fun save() {
        store[SecureStore.OUTBOX] = TrackerJson.encodeToString(Outbox.serializer(), outbox)
    }

    companion object {
        const val SECOND = 1_000L
        const val MINUTE = 60_000L
        private const val MAX_INTERVAL_MINUTES = 60
        private const val MAX_SESSIONS = 50
        private const val MAX_INTERVALS = 200
    }
}
