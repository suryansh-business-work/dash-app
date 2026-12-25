package cloud.dashapp.tracker

/** Counting with days as the device API writes them (`YYYY-MM-DD`): days since 1970-01-01, weeks and names. */
@Suppress("MagicNumber") // the numbers of the Gregorian calendar
object Calendar {
    val WEEKDAYS = listOf("Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun")
    private val MONTHS = listOf("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")
    private const val WEEK = 7

    /** Days since 1970-01-01. */
    fun number(day: String): Int {
        val (y, m, d) = day.split("-").map { it.toInt() }
        val year = if (m <= 2) y - 1 else y
        val era = year.floorDiv(400)
        val yearOfEra = year - era * 400
        val dayOfYear = (153 * ((m + 9) % 12) + 2) / 5 + d - 1
        val dayOfEra = yearOfEra * 365 + yearOfEra / 4 - yearOfEra / 100 + dayOfYear
        return era * 146_097 + dayOfEra - 719_468
    }

    /** The day that is [number] days after 1970-01-01. */
    fun day(number: Int): String {
        val z = number + 719_468
        val era = z.floorDiv(146_097)
        val dayOfEra = z - era * 146_097
        val yearOfEra = (dayOfEra - dayOfEra / 1460 + dayOfEra / 36_524 - dayOfEra / 146_096) / 365
        val dayOfYear = dayOfEra - (365 * yearOfEra + yearOfEra / 4 - yearOfEra / 100)
        val shifted = (5 * dayOfYear + 2) / 153
        val d = dayOfYear - (153 * shifted + 2) / 5 + 1
        val m = if (shifted < 10) shifted + 3 else shifted - 9
        val y = yearOfEra + era * 400 + if (m <= 2) 1 else 0
        return "${pad(y, 4)}-${pad(m)}-${pad(d)}"
    }

    fun plus(
        day: String,
        days: Int,
    ): String = day(number(day) + days)

    /** 0 for a Monday, 6 for a Sunday. */
    fun weekday(day: String): Int = (number(day) + 3).mod(WEEK)

    /** The weeks of the month of [day], from Monday; null where another month's day would stand. */
    fun weeks(day: String): List<List<String?>> {
        val (first, last) = Dates.month(day)
        val days = List<String?>(weekday(first)) { null } + (number(first)..number(last)).map(::day)
        return days.chunked(WEEK).map { it + List(WEEK - it.size) { null } }
    }

    /** `Mon 21 Sep`. */
    fun label(day: String): String {
        val (_, m, d) = day.split("-").map { it.toInt() }
        return "${WEEKDAYS[weekday(day)]} $d ${MONTHS[m - 1]}"
    }

    /** `Sep 2026`. */
    fun monthLabel(day: String): String {
        val (y, m) = day.split("-").map { it.toInt() }
        return "${MONTHS[m - 1]} $y"
    }

    /** `14:05`: the moment [at] on a clock that is [offsetMs] ahead of UTC. */
    fun clock(
        at: Long,
        offsetMs: Long,
    ): String {
        val minutes = (at + offsetMs).mod(DAY_MS) / Recorder.MINUTE
        return "${pad((minutes / 60).toInt())}:${pad((minutes % 60).toInt())}"
    }

    private fun pad(
        n: Int,
        width: Int = 2,
    ): String = n.toString().padStart(width, '0')

    const val DAY_MS = 86_400_000L
}
