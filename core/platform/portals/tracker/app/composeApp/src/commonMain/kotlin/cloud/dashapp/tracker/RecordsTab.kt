package cloud.dashapp.tracker

import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.decodeToImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import cloud.dashapp.sdui.compose.LocalDashPalette
import kotlinx.coroutines.launch

/** Records: the sessions and screenshots of any day, with delete while the organization allows it. */
@Composable
fun RecordsTab(model: AppModel) {
    val scope = rememberCoroutineScope()
    val history = model.history
    val day by history.day.collectAsState()
    val beat by model.beat.collectAsState()
    val today = beat?.today?.day.orEmpty()
    var shown by remember { mutableStateOf(history.recordsDay) }
    val go: (suspend () -> Unit) -> Unit = { load ->
        scope.launch {
            load()
            shown = history.recordsDay
        }
    }
    LaunchedEffect(today) {
        history.loadDay()
        shown = history.recordsDay
    }
    Page("Records") {
        if (shown.isNotEmpty()) {
            Stepper(Calendar.label(shown), "records:step", shown < today) { step -> go { history.stepDay(step) } }
            DayPicker(shown, today, "records:pick", "Choose a day") { picked -> go { history.loadDay(picked) } }
        }
        val d = day
        if (d == null) {
            Text("Nothing to show yet.")
            return@Page
        }
        Text("Worked ${Dates.hours(d.day.workedMs)}", modifier = Modifier.testTag("records:day"))
        d.attendance?.let { Text("Attendance: ${it.label}") }
        Sessions(model, d.sessions)
        Section("Screenshots") {
            if (beat?.settings?.screenshots?.inApp == false) {
                Text("Your organization shows screenshots only on your page in the portal.")
            } else {
                Gallery(model, d.screenshots)
            }
        }
        TextButton(model::openPortal, Modifier.testTag("records:portal")) { Text("Open my page in the portal") }
    }
}

@Composable
private fun Sessions(
    model: AppModel,
    sessions: List<DaySession>,
) = Section("Sessions") {
    if (sessions.isEmpty()) Text("No sessions on this day.")
    val clock = { at: Long -> Calendar.clock(at, model.platform.utcOffsetMs(at)) }
    sessions.forEach { s ->
        Column(Modifier.testTag("session:${s.id}")) {
            Text("${s.project ?: "No project"}${s.task?.let { " / $it" } ?: ""}: ${Dates.hours(s.activeMs)}")
            Text("${clock(s.startedAt)} to ${s.endedAt?.let(clock) ?: "now"}", style = MaterialTheme.typography.bodySmall)
        }
    }
}

/** The day's pictures, two in a row; a tap shows one in full. */
@Composable
private fun Gallery(
    model: AppModel,
    shots: List<DayShot>,
) {
    val scope = rememberCoroutineScope()
    val pictures by model.history.pictures.collectAsState()
    var open by remember { mutableStateOf<DayShot?>(null) }
    LaunchedEffect(shots) { model.history.loadPictures() }
    if (shots.isEmpty()) Text("No screenshots on this day.")
    shots.chunked(2).forEach { pair ->
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            pair.forEach { s ->
                Column(Modifier.weight(1f)) {
                    Box(Modifier.clickable { open = s }.testTag("shot:${s.id}")) { Picture(pictures[s.id], about(model, s), ContentScale.Crop) }
                    Text(about(model, s), style = MaterialTheme.typography.labelSmall)
                }
            }
            if (pair.size == 1) Box(Modifier.weight(1f))
        }
    }
    open?.let { s ->
        FullPicture(model, s, pictures[s.id], onClose = { open = null }) {
            open = null
            scope.launch { model.deleteShot(s.id) }
        }
    }
}

private fun about(
    model: AppModel,
    s: DayShot,
) = Calendar.clock(s.takenAt, model.platform.utcOffsetMs(s.takenAt)) + (s.activity?.let { ", $it% active" } ?: "") + if (s.blurred) ", blurred" else ""

/** The picture in its full size over the page, the small one until it is here. */
@Composable
private fun FullPicture(
    model: AppModel,
    shot: DayShot,
    small: ByteArray?,
    onClose: () -> Unit,
    onDelete: () -> Unit,
) {
    var bytes by remember(shot.id) { mutableStateOf(small) }
    LaunchedEffect(shot.id) { model.history.picture(shot.id)?.let { bytes = it } }
    Dialog(onDismissRequest = onClose) {
        Surface(shape = RoundedCornerShape(12.dp)) {
            Column(Modifier.testTag("shot:open")) {
                Picture(bytes, about(model, shot), ContentScale.Fit)
                Row {
                    TextButton(onClose, Modifier.testTag("shot:close")) { Text("Close") }
                    if ((shot.deletableUntil ?: 0) > model.platform.now()) {
                        TextButton(onDelete, Modifier.testTag("shot:${shot.id}:delete")) { Text("Delete") }
                    }
                }
            }
        }
    }
}

@Composable
private fun Picture(
    bytes: ByteArray?,
    label: String,
    scale: ContentScale,
) {
    val image = remember(bytes) { bytes?.let(::decoded) }
    val box = Modifier.fillMaxWidth().aspectRatio(SHAPE).clip(RoundedCornerShape(8.dp))
    when {
        image != null -> Image(image, "Screenshot, $label", box, contentScale = scale)
        bytes != null -> Text("This picture cannot be shown.", box)
        else ->
            Surface(box, color = LocalDashPalette.current.border.copy(alpha = FAINT)) {
                Box(contentAlignment = Alignment.Center) { Text("Loading", style = MaterialTheme.typography.labelSmall) }
            }
    }
}

/** The picture of [bytes], or null when they are none. */
@Suppress("TooGenericExceptionCaught") // every platform throws its own when a picture is broken
private fun decoded(bytes: ByteArray): ImageBitmap? =
    try {
        bytes.decodeToImageBitmap()
    } catch (_: Exception) {
        null
    }

private const val SHAPE = 4f / 3
private const val FAINT = 0.3f
