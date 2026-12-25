package cloud.dashapp.tracker

/** A stretch of days beside the stretch of the same length before it. */
data class Overview(
    val days: Int,
    val workedMs: Long,
    val targetMs: Long,
    val idleMs: Long,
    /** Active time as a share of active and idle time, 0 to 100, or null without any. */
    val activity: Int?,
    /** Days with work on them. */
    val present: Int,
    val beforeMs: Long,
) {
    /** How much more (or less) was worked than before, in percent; null when nothing was worked before. */
    val change: Int? get() = if (beforeMs == 0L) null else ((workedMs - beforeMs) * PERCENT / beforeMs).toInt()

    val averageMs: Long get() = if (present == 0) 0 else workedMs / present
}

/** One bar of a chart: its label, its value, and what a screen reader says for it. */
data class Bar(
    val label: String,
    val value: Long,
    val spoken: String,
)

private const val PERCENT = 100

/** The figures of the dashboard and the report, counted from what the portal answers. */
object Figures {
    const val WEEK = 7
    const val MONTH = 30
    private const val HOUR_MS = 3_600_000L
    private const val HOURS = 24
    private const val MIN_HOURS = 8

    /** The last [length] days up to and with [today], and the same number of days before them, from [days]. */
    fun overview(
        days: List<DayTotals>,
        today: String,
        length: Int,
    ): Overview {
        val from = Calendar.plus(today, 1 - length)
        val before = Calendar.plus(from, -length)
        val now = days.filter { it.day in from..today }
        val active = now.sumOf { it.activeMs }
        val idle = now.sumOf { it.idleMs }
        return Overview(
            days = length,
            workedMs = now.sumOf { it.workedMs },
            targetMs = now.sumOf { it.targetMs },
            idleMs = idle,
            activity = if (active + idle == 0L) null else (active * PERCENT / (active + idle)).toInt(),
            present = now.count { it.workedMs > 0 },
            beforeMs = days.filter { it.day >= before && it.day < from }.sumOf { it.workedMs },
        )
    }

    fun hourBars(days: List<DayTotals>): List<Bar> =
        days.map { Bar(it.day.takeLast(2), it.workedMs, "${Calendar.label(it.day)} ${Dates.hours(it.workedMs)}") }

    fun activityBars(days: List<DayTotals>): List<Bar> =
        days.map { d ->
            Bar(d.day.takeLast(2), (d.activity ?: 0).toLong(), "${Calendar.label(d.day)} " + (d.activity?.let { "$it%" } ?: "no work"))
        }

    /**
     * The active time of a day hour by hour. The portal tells the active time of a whole session, so it is spread evenly
     * over the session. Only the hours with work are shown, at least [MIN_HOURS] of them.
     */
    fun dayBars(
        sessions: List<DaySession>,
        now: Long,
        offsetMs: Long,
    ): List<Bar> {
        val hours = LongArray(HOURS)
        sessions.forEach { s ->
            val end = s.endedAt ?: now
            val length = end - s.startedAt
            if (length <= 0) return@forEach
            var at = s.startedAt
            while (at < end) {
                val next = minOf(end, ((at + offsetMs) / HOUR_MS + 1) * HOUR_MS - offsetMs)
                hours[((at + offsetMs) / HOUR_MS).mod(HOURS)] += s.activeMs * (next - at) / length
                at = next
            }
        }
        val first = hours.indexOfFirst { it > 0 }
        if (first < 0) return emptyList()
        val last = maxOf(hours.indexOfLast { it > 0 }, minOf(first + MIN_HOURS - 1, HOURS - 1))
        return (first..last).map { h ->
            val label = h.toString().padStart(2, '0')
            Bar(label, hours[h], "$label:00 ${Dates.hours(hours[h])}")
        }
    }

    /** How far the day is, 0 to 1; without a target any work fills it. */
    fun progress(
        workedMs: Long,
        targetMs: Long,
    ): Float =
        when {
            targetMs > 0 -> (workedMs.toFloat() / targetMs).coerceIn(0f, 1f)
            workedMs > 0 -> 1f
            else -> 0f
        }

    /** The days as a table that a spreadsheet opens: hours as decimal numbers, quotes where the text needs them. */
    fun csv(days: List<DayTotals>): String {
        val rows =
            days.map { d ->
                listOf(
                    d.day,
                    d.status,
                    d.name.orEmpty(),
                    decimal(d.workedMs),
                    decimal(d.activeMs),
                    decimal(d.offComputerMs),
                    decimal(d.idleMs),
                    decimal(d.targetMs),
                    d.activity?.toString().orEmpty(),
                )
            }
        val head = listOf("Day", "Status", "Name", "Worked hours", "Active hours", "Off-computer hours", "Idle hours", "Target hours", "Activity %")
        return (listOf(head) + rows).joinToString("\r\n", postfix = "\r\n") { row -> row.joinToString(",", transform = ::cell) }
    }

    /** A cell that starts like a formula gets a quote mark in front, so no spreadsheet runs it. */
    private fun cell(text: String): String {
        val safe = if (text.firstOrNull() in listOf('=', '+', '-', '@')) "'$text" else text
        return if (safe.any { it in ",\"\n\r" }) "\"" + safe.replace("\"", "\"\"") + "\"" else safe
    }

    private fun decimal(ms: Long): String {
        val hundredths = (ms * PERCENT + HOUR_MS / 2) / HOUR_MS
        return "${hundredths / PERCENT}.${(hundredths % PERCENT).toString().padStart(2, '0')}"
    }
}

/** The organization's rules in plain sentences, for Settings. */
object Rules {
    fun lines(s: Settings): List<String> =
        buildList {
            add("Time is saved in pieces of ${s.intervalMinutes} minutes and sent every ${s.syncMinutes} minutes.")
            add("Without any use you count as idle after ${minutes(s.idle.afterSeconds)}.")
            if (s.idle.pauseMinutes > 0) add("Recording pauses by itself after ${s.idle.pauseMinutes} minutes without use.")
            add(
                when (val per = s.screenshots.perInterval) {
                    0 -> "No screenshots are taken."
                    else -> "$per screenshot${if (per == 1) "" else "s"} every ${s.intervalMinutes} minutes" + if (s.screenshots.blur) ", blurred." else "."
                },
            )
            if (s.deleteScreenshots.allowed) add("You may delete a screenshot for ${s.deleteScreenshots.withinMinutes} minutes.")
            add(if (s.webcam.enabled) "A camera picture is added to screenshots." else "No camera picture is taken.")
            add(
                if (s.location.enabled) {
                    "While you record, your place is noted at most every ${s.location.everyMinutes} minutes, after ${s.location.minMeters} meters."
                } else {
                    "Your place is not noted while you record."
                },
            )
            if (s.askAttendance) add("You mark your attendance before recording starts.")
            if (s.offComputer.enabled) add("Time away can be asked for up to ${s.offComputer.maxDaysBack} days back.")
        }

    private const val MINUTE_SECONDS = 60

    private fun minutes(seconds: Int): String = if (seconds % MINUTE_SECONDS == 0) "${seconds / MINUTE_SECONDS} minutes" else "$seconds seconds"
}
