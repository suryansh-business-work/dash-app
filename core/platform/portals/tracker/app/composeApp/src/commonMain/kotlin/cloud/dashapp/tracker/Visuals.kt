package cloud.dashapp.tracker

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TimeInput
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import cloud.dashapp.sdui.compose.LocalDashPalette

/** Choice chips; [selected] is the value of the chosen one. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun Choices(
    options: List<Option>,
    selected: String?,
    tag: String,
    onPick: (String) -> Unit,
) = FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
    options.forEach { o ->
        val p = LocalDashPalette.current
        FilterChip(
            o.value == selected,
            { onPick(o.value) },
            { Text(o.label) },
            Modifier.testTag("$tag:${o.value}"),
            colors = FilterChipDefaults.filterChipColors(selectedContainerColor = p.accentSoft, selectedLabelColor = p.accentText),
        )
    }
}

/** How far the day is, as a ring or a bar, with [title] and [detail] said too. */
@Composable
fun Progress(
    share: Float,
    title: String,
    detail: String,
    asBar: Boolean,
) {
    val p = LocalDashPalette.current
    val color = MaterialTheme.colorScheme.primary
    if (asBar) {
        Column(Modifier.fillMaxWidth().testTag("progress:bar"), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(title, style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
            LinearProgressIndicator({ share }, Modifier.fillMaxWidth(), color = color, trackColor = p.border)
            Text(detail, style = MaterialTheme.typography.bodySmall)
        }
        return
    }
    Box(Modifier.fillMaxWidth().testTag("progress:ring"), contentAlignment = Alignment.Center) {
        Canvas(Modifier.size(RING.dp)) {
            val stroke = Stroke(RING_WIDTH.dp.toPx(), cap = StrokeCap.Round)
            val inset = stroke.width / 2
            val box = Size(size.width - stroke.width, size.height - stroke.width)
            drawArc(p.border, 0f, FULL, false, Offset(inset, inset), box, style = stroke)
            if (share > 0) drawArc(color, TOP, FULL * share, false, Offset(inset, inset), box, style = stroke)
        }
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            Text(title, style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
            Text(detail, style = MaterialTheme.typography.bodySmall)
        }
    }
}

/** One figure with its name, for a row of them. */
data class Figure(
    val name: String,
    val value: String,
    val note: String = "",
)

/** Figures side by side, two in a row. */
@Composable
fun Tiles(figures: List<Figure>) =
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        figures.chunked(2).forEach { pair ->
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                pair.forEach { f ->
                    Column(Modifier.weight(1f).testTag("tile:${f.name}")) {
                        Text(f.name, style = MaterialTheme.typography.labelMedium, color = LocalDashPalette.current.textMuted)
                        Text(f.value, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                        if (f.note.isNotEmpty()) Text(f.note, style = MaterialTheme.typography.labelSmall)
                    }
                }
                if (pair.size == 1) Box(Modifier.weight(1f))
            }
        }
    }

/** Bars with their labels under them (every few when they are many) and the highest value above. */
@Composable
fun BarChart(
    bars: List<Bar>,
    tag: String,
    top: (Long) -> String,
) {
    if (bars.isEmpty()) {
        Text("No time to show yet.", modifier = Modifier.testTag("$tag:empty"))
        return
    }
    val p = LocalDashPalette.current
    val color = p.series.first()
    val highest = bars.maxOf { it.value }.coerceAtLeast(1)
    val every = (bars.size + MAX_LABELS - 1) / MAX_LABELS
    Column(Modifier.fillMaxWidth().testTag(tag).semantics { contentDescription = bars.joinToString(", ") { it.spoken } }, Arrangement.spacedBy(4.dp)) {
        Text(top(bars.maxOf { it.value }), style = MaterialTheme.typography.labelSmall, color = p.textMuted)
        Canvas(Modifier.fillMaxWidth().height(CHART.dp)) {
            val slot = size.width / bars.size
            drawLine(p.border, Offset(0f, size.height), Offset(size.width, size.height), strokeWidth = 1f)
            bars.forEachIndexed { i, b ->
                val h = size.height * b.value / highest
                drawRect(color, Offset(slot * i + slot * (1 - BAR_SHARE) / 2, size.height - h), Size(slot * BAR_SHARE, h))
            }
        }
        Row(Modifier.fillMaxWidth()) {
            bars.filterIndexed { i, _ -> i % every == 0 }.forEach {
                Text(it.label, Modifier.weight(1f), style = MaterialTheme.typography.labelSmall, color = p.textMuted, textAlign = if (every == 1) TextAlign.Center else TextAlign.Start)
            }
        }
    }
}

/** A month as a grid of days; [under] writes a line under the number, [enabled] says which days open. */
@Composable
fun MonthGrid(
    month: String,
    tag: String,
    selected: String = "",
    enabled: (String) -> Boolean = { true },
    under: (String) -> String = { "" },
    onPick: (String) -> Unit,
) = Column(Modifier.fillMaxWidth().testTag(tag)) {
    val p = LocalDashPalette.current
    Row {
        Calendar.WEEKDAYS.forEach {
            Text(it.take(2), Modifier.weight(1f), textAlign = TextAlign.Center, style = MaterialTheme.typography.labelSmall, color = p.textMuted)
        }
    }
    Calendar.weeks(month).forEach { week ->
        Row {
            week.forEach { day ->
                if (day == null) {
                    Box(Modifier.weight(1f))
                } else {
                    val open = enabled(day)
                    val chosen = day == selected
                    val scheme = MaterialTheme.colorScheme
                    Column(
                        Modifier
                            .weight(1f)
                            .clip(RoundedCornerShape(8.dp))
                            .background(if (chosen) scheme.primary else scheme.surface.copy(alpha = 0f))
                            .clickable(enabled = open) { onPick(day) }
                            .padding(vertical = 6.dp)
                            .testTag("$tag:$day"),
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        val color = if (chosen) scheme.onPrimary else if (open) scheme.onSurface else p.textMuted
                        Text(day.takeLast(2).trimStart('0'), color = color, style = MaterialTheme.typography.bodyMedium)
                        val line = under(day)
                        if (line.isNotEmpty()) Text(line, color = color, style = MaterialTheme.typography.labelSmall, maxLines = 1)
                    }
                }
            }
        }
    }
}

/** Arrows around a title, to go one step back or on. */
@Composable
fun Stepper(
    title: String,
    tag: String,
    mayGoOn: Boolean,
    onStep: (Int) -> Unit,
) = Row(verticalAlignment = Alignment.CenterVertically) {
    TextButton({ onStep(-1) }, Modifier.testTag("$tag:prev").semantics { contentDescription = "Before" }) { Text("‹") }
    Text(title, Modifier.testTag("$tag:title"), fontWeight = FontWeight.SemiBold)
    TextButton({ onStep(1) }, Modifier.testTag("$tag:next").semantics { contentDescription = "After" }, enabled = mayGoOn) { Text("›") }
}

/** A button with the chosen day that opens a month to choose another one, up to [last]. */
@Composable
fun DayPicker(
    day: String,
    last: String,
    tag: String,
    label: String = if (day.isEmpty()) "Choose a day" else Calendar.label(day),
    onPick: (String) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    var month by remember(day) { mutableStateOf(day.ifEmpty { last }) }
    OutlinedButton({ open = true }, Modifier.testTag(tag)) { Text(label) }
    if (!open || month.isEmpty()) return
    AlertDialog(
        onDismissRequest = { open = false },
        confirmButton = { TextButton({ open = false }) { Text("Close") } },
        text = {
            Column {
                Stepper(Calendar.monthLabel(month), "$tag:month", Dates.shift(month, 1) <= last) { month = Dates.shift(month, it) }
                MonthGrid(month, "$tag:grid", selected = day, enabled = { it <= last }) {
                    open = false
                    onPick(it)
                }
            }
        },
    )
}

/** A button with the chosen time of day; empty is allowed. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ClockPicker(
    time: String,
    empty: String,
    tag: String,
    onPick: (String) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    OutlinedButton({ open = true }, Modifier.testTag(tag)) { Text(time.ifEmpty { empty }) }
    if (!open) return
    val (hour, minute) = time.ifEmpty { NOON }.split(":").map { it.toInt() }
    val state = rememberTimePickerState(hour, minute, is24Hour = true)
    AlertDialog(
        onDismissRequest = { open = false },
        confirmButton = {
            TextButton({
                open = false
                onPick("${state.hour.toString().padStart(2, '0')}:${state.minute.toString().padStart(2, '0')}")
            }, Modifier.testTag("$tag:ok")) { Text("Use it") }
        },
        dismissButton = {
            TextButton({
                open = false
                onPick("")
            }, Modifier.testTag("$tag:clear")) { Text("Leave it empty") }
        },
        text = { TimeInput(state) },
    )
}

/** A button that opens a long list with a search field. */
@Composable
fun SearchPicker(
    label: String,
    options: List<String>,
    tag: String,
    onPick: (String) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    var search by remember { mutableStateOf("") }
    OutlinedButton({ open = true }, Modifier.testTag(tag)) { Text(label) }
    if (!open) return
    val words = search.trim().replace(' ', '_')
    val found = options.filter { it.contains(words, ignoreCase = true) }.take(MAX_FOUND)
    AlertDialog(
        onDismissRequest = { open = false },
        confirmButton = { TextButton({ open = false }) { Text("Close") } },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(search, { search = it }, Modifier.fillMaxWidth().testTag("$tag:search"), label = { Text("Search") }, singleLine = true)
                if (found.isEmpty()) Text("Nothing has this name.")
                LazyColumn(Modifier.height(LIST.dp)) {
                    items(found) { o ->
                        Text(
                            o,
                            Modifier
                                .fillMaxWidth()
                                .clickable {
                                    open = false
                                    onPick(o)
                                }.padding(vertical = 10.dp)
                                .testTag("$tag:$o"),
                        )
                    }
                }
            }
        },
    )
}

/** Places on a plain plan: north is up, the ring is the first one, the line the way between them. No map is asked anywhere. */
@Composable
fun PlacePlan(places: List<PlaceRow>) {
    val p = LocalDashPalette.current
    val color = MaterialTheme.colorScheme.primary
    val spots = plan(places)
    Box(
        Modifier
            .fillMaxWidth()
            .height(CHART.dp)
            .clip(RoundedCornerShape(8.dp))
            .background(p.border.copy(alpha = FAINT))
            .testTag("places:plan")
            .semantics { contentDescription = "Plan of ${places.size} places" },
    ) {
        Canvas(Modifier.fillMaxSize().padding(16.dp)) {
            val at = spots.map { Offset(it.first * size.width, it.second * size.height) }
            at.zipWithNext { a, b -> drawLine(color.copy(alpha = HALF), a, b, strokeWidth = 2.dp.toPx()) }
            at.forEachIndexed { i, o ->
                if (i == 0) drawCircle(color, 8.dp.toPx(), o, style = Stroke(2.dp.toPx())) else drawCircle(color, 5.dp.toPx(), o)
            }
        }
    }
}

/** Where each place stands on the plan, 0 to 1 from the left and from the top, with the same scale both ways. */
fun plan(places: List<PlaceRow>): List<Pair<Float, Float>> {
    if (places.isEmpty()) return emptyList()
    val left = places.minOf { it.longitude }
    val right = places.maxOf { it.longitude }
    val south = places.minOf { it.latitude }
    val north = places.maxOf { it.latitude }
    val span = maxOf(right - left, north - south, SMALLEST)
    return places.map { p ->
        val x = (p.longitude - (left + right) / 2) / span + HALF
        val y = ((south + north) / 2 - p.latitude) / span + HALF
        x.toFloat() to y.toFloat()
    }
}

private const val RING = 170
private const val RING_WIDTH = 14
private const val FULL = 360f
private const val TOP = -90f
private const val CHART = 130
private const val BAR_SHARE = 0.7f
private const val MAX_LABELS = 10
private const val MAX_FOUND = 60
private const val LIST = 320
private const val NOON = "12:00"
private const val FAINT = 0.3f
private const val HALF = 0.5f

/** About 50 metres: people who stayed in one building are one spot, not a cloud over the whole plan. */
private const val SMALLEST = 0.0005
