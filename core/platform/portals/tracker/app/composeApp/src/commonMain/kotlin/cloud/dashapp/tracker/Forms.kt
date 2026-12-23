package cloud.dashapp.tracker

/** Field errors of one form, shown under each field; empty when the form may be sent. */
typealias FieldErrors = Map<String, String>

/**
 * The checks of every form, the same the server makes (device API sections 5, 10, 11, 11a, 13), so the person sees the
 * problem under the field before anything is sent. The server's own `fields` answer is shown the same way.
 */
object Forms {
    private val LOGIN = Regex("^[a-z0-9-]{3,40}$")
    private val DAY = Regex("^\\d{4}-\\d{2}-\\d{2}$")
    private val TIME = Regex("^([01]\\d|2[0-3]):[0-5]\\d$")
    private val ZONE = Regex("^[A-Za-z_]+(/[A-Za-z0-9_+\\-]+)*$")
    const val MAX_NAME = 120
    const val MAX_PRESENCE_NOTE = 140
    const val MAX_NOTE = 500
    const val MAX_MESSAGE = 2_000
    const val MAX_CLAIM_MINUTES = 960
    private const val MIN_CLAIM_NOTE = 3

    /** The organization's link is optional; when given it is 3 to 40 of a-z, 0-9 and "-". */
    fun login(link: String): FieldErrors {
        val l = link.trim().lowercase()
        return if (l.isEmpty() || LOGIN.matches(l)) emptyMap() else mapOf("login" to "Use 3 to 40 letters, digits or dashes.")
    }

    fun consent(
        name: String,
        required: Boolean,
    ): FieldErrors =
        when {
            required && name.isBlank() -> mapOf("name" to "Type your full name to accept.")
            name.trim().length > MAX_NAME -> mapOf("name" to "Use at most $MAX_NAME characters.")
            else -> emptyMap()
        }

    fun presence(note: String): FieldErrors =
        if (note.trim().length > MAX_PRESENCE_NOTE) mapOf("note" to "Use at most $MAX_PRESENCE_NOTE characters.") else emptyMap()

    fun attendance(
        status: String,
        note: String,
        statuses: List<Option>,
    ): FieldErrors =
        buildMap {
            if (statuses.none { it.value == status }) put("status", "Choose how you work today.")
            if (note.trim().length > MAX_NOTE) put("note", "Use at most $MAX_NOTE characters.")
        }

    fun message(text: String): FieldErrors =
        when {
            text.isBlank() -> mapOf("text" to "Write a message.")
            text.trim().length > MAX_MESSAGE -> mapOf("text" to "Use at most $MAX_MESSAGE characters.")
            else -> emptyMap()
        }

    fun timeZone(zone: String): FieldErrors {
        val z = zone.trim()
        return if (z.isEmpty() || ZONE.matches(z)) emptyMap() else mapOf("timeZone" to "Use a time zone name like Europe/Lisbon.")
    }

    /** An off-computer claim: a day not in the future, an optional time of day, 1 minute to 16 hours, a reason, a note. */
    @Suppress("LongParameterList")
    fun claim(
        day: String,
        from: String,
        minutes: String,
        reason: String,
        note: String,
        today: String,
        reasons: List<Option>,
    ): FieldErrors =
        buildMap {
            when {
                !DAY.matches(day.trim()) -> put("day", "Use a date like 2026-09-21.")
                today.isNotEmpty() && day.trim() > today -> put("day", "Choose today or a day before.")
            }
            if (from.isNotBlank() && !TIME.matches(from.trim())) put("from", "Use a time like 14:30, or leave it empty.")
            val m = minutes.trim().toIntOrNull()
            if (m == null || m < 1 || m > MAX_CLAIM_MINUTES) put("minutes", "Use 1 to $MAX_CLAIM_MINUTES minutes.")
            if (reasons.none { it.value == reason }) put("reason", "Choose a reason.")
            val n = note.trim().length
            if (n < MIN_CLAIM_NOTE || n > MAX_NOTE) put("note", "Write $MIN_CLAIM_NOTE to $MAX_NOTE characters.")
        }
}

/** Days as the device API writes them (`YYYY-MM-DD`), without a date library. */
object Dates {
    /** The first and the last day of the month of [day]. */
    fun month(day: String): Pair<String, String> {
        val (y, m) = day.split("-").let { it[0].toInt() to it[1].toInt() }
        return "${pad(y, 4)}-${pad(m)}-01" to "${pad(y, 4)}-${pad(m)}-${pad(length(y, m))}"
    }

    /** The month before ([step] -1) or after (+1) the one of [day], as its first day. */
    fun shift(
        day: String,
        step: Int,
    ): String {
        val (y, m) = day.split("-").let { it[0].toInt() to it[1].toInt() }
        val index = y * MONTHS + (m - 1) + step
        return "${pad(index / MONTHS, 4)}-${pad(index % MONTHS + 1)}-01"
    }

    private fun pad(
        n: Int,
        width: Int = 2,
    ): String = n.toString().padStart(width, '0')

    @Suppress("MagicNumber")
    private fun length(
        y: Int,
        m: Int,
    ): Int =
        when (m) {
            2 -> if (y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)) 29 else 28
            4, 6, 9, 11 -> 30
            else -> 31
        }

    /** `7h 05m`: a duration as the person reads it. */
    fun hours(ms: Long): String {
        val minutes = ms / Recorder.MINUTE
        return "${minutes / MINUTES_PER_HOUR}h ${(minutes % MINUTES_PER_HOUR).toString().padStart(2, '0')}m"
    }

    private const val MONTHS = 12
    private const val MINUTES_PER_HOUR = 60
}

/** One line of "What this phone records": what is not recorded is stated too. */
data class RecordLine(
    val id: String,
    val recorded: Boolean,
    val title: String,
    val detail: String,
)

/**
 * The app's own, plain account of what this phone records, from what the system allows ([Capabilities]) and what the
 * workspace asks ([Settings]). Shown on the consent screen beside the workspace's text, and in Settings.
 */
object PhoneRecords {
    const val NOTHING_WHEN_STOPPED = "Nothing at all is recorded while tracking is stopped or paused."

    fun lines(
        caps: Capabilities,
        settings: Settings?,
    ): List<RecordLine> =
        listOf(
            if (caps.background) {
                RecordLine(
                    "time",
                    true,
                    "Time worked, and whether you are active or idle",
                    "The screen being off or locked counts as idle. Tracking goes on with the app closed, " +
                        "and a notification stays up for as long as it does.",
                )
            } else {
                RecordLine(
                    "time",
                    true,
                    "Time worked, while the tracker is open",
                    "This phone lets no app see anything beyond itself, so leaving the tracker counts as idle.",
                )
            },
            RecordLine("input", false, "Key presses and taps: never", "No phone lets an app count them, and nothing you type is ever read."),
            RecordLine("apps", false, "Which apps you use: never", "The app records no other app's name and nothing that is on the screen."),
            shots(caps, settings),
            webcam(caps, settings),
        )

    private fun shots(
        caps: Capabilities,
        settings: Settings?,
    ): RecordLine {
        val per = settings?.screenshots?.perInterval ?: 0
        return when {
            !caps.screenshots -> RecordLine("screenshots", false, "Screenshots: not on this phone", "The system does not let apps capture the screen.")
            per == 0 -> RecordLine("screenshots", false, "Screenshots: switched off", "Your organization takes no screenshots.")
            else ->
                RecordLine(
                    "screenshots",
                    true,
                    "Screenshots, after you allow it each time tracking starts",
                    "$per every ${settings?.intervalMinutes ?: 0} minutes while you track and use the phone, never while it is " +
                        "locked or paused. Each one shows a notification." + if (settings?.screenshots?.blur == true) " They are blurred first." else "",
                )
        }
    }

    private fun webcam(
        caps: Capabilities,
        settings: Settings?,
    ): RecordLine =
        when {
            !caps.webcam -> RecordLine("webcam", false, "Camera picture: not on this phone", "The system does not let apps use the camera in the background.")
            settings?.webcam?.enabled != true || settings.screenshots.perInterval == 0 ->
                RecordLine("webcam", false, "Camera picture: switched off", "Your organization adds no camera picture.")
            else ->
                RecordLine(
                    "webcam",
                    true,
                    "A small front-camera picture in the screenshot's corner",
                    "One still per screenshot, after you allow the camera. Never a video, never sound.",
                )
        }
}
