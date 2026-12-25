package cloud.dashapp.tracker

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

/** Report: the last days beside the days before, a month as a calendar, charts and a table, and the earnings. */
@Composable
fun ReportTab(model: AppModel) {
    val scope = rememberCoroutineScope()
    val history = model.history
    val month by history.month.collectAsState()
    val earnings by history.earnings.collectAsState()
    val beat by model.beat.collectAsState()
    val today = beat?.today?.day.orEmpty()
    var shown by remember { mutableStateOf(history.reportMonth) }
    val go: (suspend () -> Unit) -> Unit = { load ->
        scope.launch {
            load()
            shown = history.reportMonth
        }
    }
    LaunchedEffect(today) {
        history.loadRecent()
        history.loadMonth()
        shown = history.reportMonth
    }
    val open = { day: String ->
        scope.launch { history.loadDay(day) }
        model.select(Tab.Records)
    }
    Page("Report") {
        LastDays(model, today)
        if (shown.isNotEmpty()) {
            Stepper(Calendar.monthLabel(shown), "report", Dates.shift(shown, 1) <= today) { step -> go { history.loadMonth(step) } }
            DayPicker("", today, "report:pick") { day -> go { history.showMonth(day) } }
        }
        month?.let { m ->
            Section("Month") {
                Text("Worked ${Dates.hours(m.total.workedMs)} of ${Dates.hours(m.total.targetMs)}", modifier = Modifier.testTag("report:total"))
                if (m.total.missingMs > 0) Text("Missing ${Dates.hours(m.total.missingMs)}")
                m.total.activity?.let { Text("Activity $it%") }
                val worked = m.days.associate { it.day to it.workedMs }
                MonthGrid(
                    shown.ifEmpty { today },
                    "report:grid",
                    enabled = { it <= today },
                    under = { day -> worked[day]?.takeIf { it > 0 }?.let { Dates.hours(it).substringBefore(' ') }.orEmpty() },
                ) { open(it) }
                Text("Tap a day for its sessions and screenshots.", style = MaterialTheme.typography.bodySmall)
            }
            DayTable(m.days.filter { it.status != AppModel.FUTURE }) { open(it) }
            TextButton(model::shareMonth, Modifier.testTag("report:share")) { Text("Share as a table (CSV)") }
        }
        earnings?.takeIf { it.rate != null }?.let { e ->
            Section("Earnings") {
                Text("Today ${e.today.amount} ${e.currency}", modifier = Modifier.testTag("earnings"))
                Text("This month ${e.month.amount} ${e.currency}")
            }
        }
    }
}

/** The last 7 or 30 days: figures beside the days before them, hours and activity as bars. */
@Composable
private fun LastDays(
    model: AppModel,
    today: String,
) {
    val recent by model.history.recent.collectAsState()
    var length by remember { mutableStateOf(Figures.WEEK) }
    if (recent.isEmpty() || today.isEmpty()) return
    val o = Figures.overview(recent, today, length)
    val from = Calendar.plus(today, 1 - length)
    val days = recent.filter { it.day in from..today }
    Section("Last $length days") {
        Choices(listOf(Option("7", "7 days"), Option("30", "30 days")), "$length", "report:length") { length = it.toInt() }
        val change = o.change
        Tiles(
            listOf(
                Figure("Worked", Dates.hours(o.workedMs), if (change == null) "" else "${if (change > 0) "+" else ""}$change% against the $length days before"),
                Figure("Target", Dates.hours(o.targetMs)),
                Figure("On a working day", Dates.hours(o.averageMs), "${o.present} days with work"),
                Figure("Activity", o.activity?.let { "$it%" } ?: "None", "${Dates.hours(o.idleMs)} idle"),
            ),
        )
        Text("Hours worked", style = MaterialTheme.typography.labelMedium)
        BarChart(Figures.hourBars(days), "report:hours") { "Up to ${Dates.hours(it)}" }
        Text("Activity", style = MaterialTheme.typography.labelMedium)
        BarChart(Figures.activityBars(days), "report:activity") { "Up to $it%" }
    }
}

@Composable
private fun DayTable(
    days: List<DayTotals>,
    onOpen: (String) -> Unit,
) = Section("Days") {
    val small = MaterialTheme.typography.bodySmall
    Row {
        listOf("Day", "Worked", "Target", "Active").forEach { Text(it, Modifier.weight(1f), style = MaterialTheme.typography.labelMedium) }
    }
    days.forEach { d ->
        Row(Modifier.fillMaxWidth().clickable { onOpen(d.day) }.padding(vertical = 6.dp).testTag("report:${d.day}")) {
            Text(Calendar.label(d.day), Modifier.weight(1f), style = small)
            Text(Dates.hours(d.workedMs), Modifier.weight(1f), style = small)
            Text(d.name ?: STATUS[d.status] ?: Dates.hours(d.targetMs), Modifier.weight(1f), style = small)
            Text(d.activity?.let { "$it%" }.orEmpty(), Modifier.weight(1f), style = small)
        }
    }
}

/** Days without a target say what they are. */
private val STATUS = mapOf("leave" to "Leave", "holiday" to "Holiday", "weekly" to "Day off")
