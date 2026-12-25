package cloud.dashapp.tracker

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** The person's own recorded time: a day with its sessions and pictures, a month, and the last 7 or 30 days. */
class History(
    private val api: DeviceApi,
    private val today: () -> String,
) {
    private val dayFlow = MutableStateFlow<DayDetail?>(null)
    val day: StateFlow<DayDetail?> = dayFlow.asStateFlow()

    private val todayFlow = MutableStateFlow<DayDetail?>(null)

    /** Today with its sessions, for the chart of the dashboard. */
    val now: StateFlow<DayDetail?> = todayFlow.asStateFlow()

    private val monthFlow = MutableStateFlow<Days?>(null)
    val month: StateFlow<Days?> = monthFlow.asStateFlow()

    private val recentFlow = MutableStateFlow<List<DayTotals>>(emptyList())

    /** The last 60 days, oldest first: 30 to show and the 30 before them to compare with. */
    val recent: StateFlow<List<DayTotals>> = recentFlow.asStateFlow()

    private val earningsFlow = MutableStateFlow<Earnings?>(null)
    val earnings: StateFlow<Earnings?> = earningsFlow.asStateFlow()

    private val picturesFlow = MutableStateFlow<Map<String, ByteArray>>(emptyMap())

    /** The small pictures of the day shown, by id. In memory only, gone with the day. */
    val pictures: StateFlow<Map<String, ByteArray>> = picturesFlow.asStateFlow()

    /** The day the Records tab shows, and the first day of the month the Report tab shows. */
    var recordsDay = ""
        private set
    var reportMonth = ""
        private set

    /** The sessions and screenshots of [day] (empty: the one shown, or today). Days to come are not opened. */
    suspend fun loadDay(day: String = "") {
        val wanted = day.ifEmpty { recordsDay.ifEmpty { today() } }
        if (wanted.isEmpty() || wanted > today()) return
        if (wanted != recordsDay) {
            dayFlow.value = null
            picturesFlow.value = emptyMap()
        }
        recordsDay = wanted
        val detail = api.day(wanted).orNull()
        if (recordsDay == wanted) dayFlow.value = detail
    }

    /** The day [step] days after (or before) the one shown. */
    suspend fun stepDay(step: Int) {
        if (recordsDay.isNotEmpty()) loadDay(Calendar.plus(recordsDay, step))
    }

    suspend fun loadToday() {
        val t = today()
        if (t.isEmpty()) return
        api.day(t).orNull()?.let { todayFlow.value = it }
        api.earnings().orNull()?.let { earningsFlow.value = it }
    }

    /** Fetches the small pictures of the day shown that are not here yet, one after the other. */
    suspend fun loadPictures() {
        val shown = recordsDay
        dayFlow.value?.screenshots.orEmpty().map { it.id }.filterNot { it in picturesFlow.value }.forEach { id ->
            val bytes = api.picture(id, small = true) ?: return@forEach
            if (recordsDay != shown) return
            picturesFlow.value += id to bytes
        }
    }

    /** One picture in its full size; it is not kept. */
    suspend fun picture(id: String): ByteArray? = api.picture(id, small = false)

    /** Deletes one of the person's own screenshots while the organization allows it; answers the problem, if any. */
    suspend fun deleteShot(id: String): String? =
        when (val r = api.deleteShot(id)) {
            is Res.Ok -> {
                dayFlow.value = dayFlow.value?.let { d -> d.copy(screenshots = d.screenshots.filterNot { it.id == id }) }
                picturesFlow.value -= id
                null
            }
            is Res.Fail -> r.message
        }

    /** The days of a month: [step] -1 the one before, +1 the one after, 0 this one. */
    suspend fun loadMonth(step: Int = 0) {
        val base = reportMonth.ifEmpty { today() }
        if (base.isEmpty()) return
        reportMonth = Dates.shift(base, step)
        val (from, to) = Dates.month(reportMonth)
        monthFlow.value = api.days(from, to).orNull()
        earningsFlow.value = api.earnings().orNull()
    }

    /** The month of [day]. */
    suspend fun showMonth(day: String) {
        reportMonth = Dates.month(day).first
        loadMonth()
    }

    suspend fun loadRecent() {
        val t = today()
        if (t.isEmpty()) return
        api.days(Calendar.plus(t, 1 - 2 * Figures.MONTH), t).orNull()?.let { recentFlow.value = it.days }
    }

    fun forget() {
        dayFlow.value = null
        todayFlow.value = null
        monthFlow.value = null
        recentFlow.value = emptyList()
        earningsFlow.value = null
        picturesFlow.value = emptyMap()
        recordsDay = ""
        reportMonth = ""
    }
}
