package cloud.dashapp.tracker

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Switch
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
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

internal fun cap(s: String) = s.replaceFirstChar { it.uppercase() }

/** Today: recording, project and task, presence, attendance, and the day's figures, chart and places. */
@Composable
fun TodayTab(model: AppModel) {
    val beat by model.beat.collectAsState()
    val tracking by model.tracking.collectAsState()
    val status by model.status.collectAsState()
    val attendance by model.attendance.collectAsState()
    val scope = rememberCoroutineScope()
    val sent by model.lastSent.collectAsState()
    // The chart, the earnings and the places follow what reached the portal.
    LaunchedEffect(beat?.today?.day, sent) {
        model.history.loadToday()
        model.places.load()
    }
    Page("Today") {
        status?.let { Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.testTag("status")) }
        val b = beat
        if (b == null) {
            Text("The tracker could not be reached yet. Recording starts once it answers.")
            return@Page
        }
        if (!b.mayRecord.ok && tracking.state == RecState.Stopped && b.mayRecord.code != "attendance") {
            Text(b.mayRecord.message ?: "Recording is not allowed right now.", modifier = Modifier.testTag("mayrecord"))
        }
        if (b.mayRecord.ok || b.mayRecord.code == "attendance") Steps(attendance, tracking)
        attendance?.takeIf { it.asked && !it.marked }?.let { AttendanceForm(model, it) }
        TrackingCard(model, tracking)
        DayFigures(model, b, tracking)
        PresenceForm(model, b.presence)
        TodayPlaces(model)
        b.notices.filterNot { it.seen }.forEach { n ->
            Section(n.title.ifEmpty { "Notice" }) {
                Text(n.text)
                TextButton({ scope.launch { model.seen(n.id) } }, Modifier.testTag("notice:${n.id}")) { Text("Got it") }
            }
        }
    }
}

/** What is left to do before time counts; gone while recording. */
@Composable
private fun Steps(
    attendance: Attendance?,
    tracking: Tracking,
) {
    if (tracking.state != RecState.Stopped) return
    val steps =
        listOfNotNull(
            attendance?.takeIf { it.asked }?.let { it.marked to "Mark your attendance" },
            (tracking.project != null) to "Choose a project, if you work on one",
            false to "Press Start",
        )
    Section("Before you start") {
        steps.forEachIndexed { i, (done, text) -> Text("${if (done) "✓" else "${i + 1}."} $text", modifier = Modifier.testTag("step:${i + 1}")) }
    }
}

@Composable
private fun TrackingCard(
    model: AppModel,
    tracking: Tracking,
) {
    val scope = rememberCoroutineScope()
    val projects by model.projects.collectAsState()
    var project by remember { mutableStateOf(tracking.project) }
    var task by remember { mutableStateOf(tracking.task) }
    Section("Tracking") {
        Text(
            when (tracking.state) {
                RecState.Recording -> "Recording"
                RecState.Paused -> "Paused" + PAUSED[tracking.pauseReason].orEmpty()
                RecState.Stopped -> "Stopped"
            },
            fontWeight = FontWeight.SemiBold,
            modifier = Modifier.testTag("tracking:state"),
        )
        Choices(projects.projects.map { Option(it.id, it.name) }, project, "project") {
            project = if (project == it) null else it
            task = null
            scope.launch { model.switchTo(project, task) }
        }
        projects.projects.firstOrNull { it.id == project }?.tasks?.takeIf { it.isNotEmpty() }?.let { tasks ->
            Choices(tasks.map { Option(it.id, it.title) }, task, "task") {
                task = if (task == it) null else it
                scope.launch { model.switchTo(project, task) }
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            when (tracking.state) {
                RecState.Recording -> {
                    Button({ scope.launch { model.stopTracking() } }, Modifier.testTag("track:stop")) { Text("Stop") }
                    OutlinedButton({ scope.launch { model.pauseTracking() } }, Modifier.testTag("track:pause")) { Text("Pause") }
                }
                RecState.Paused -> {
                    Button({ scope.launch { model.resume() } }, Modifier.testTag("track:resume")) { Text("Resume") }
                    OutlinedButton({ scope.launch { model.stopTracking() } }, Modifier.testTag("track:stop")) { Text("Stop") }
                }
                RecState.Stopped ->
                    Button({ scope.launch { model.startTracking(project, task) } }, Modifier.testTag("track:start")) { Text("Start") }
            }
        }
        SyncLine(model)
    }
}

/** What still waits on the phone, and when time last reached the portal. */
@Composable
private fun SyncLine(model: AppModel) {
    val scope = rememberCoroutineScope()
    val waiting by model.waiting.collectAsState()
    val sent by model.lastSent.collectAsState()
    val at = sent?.let { "Last sent at ${Calendar.clock(it, model.platform.utcOffsetMs(it))}." }.orEmpty()
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(
            if (waiting == 0) "Everything is sent. $at".trim() else "$waiting pieces of time wait to be sent. $at".trim(),
            Modifier.weight(1f).testTag("sync"),
            style = MaterialTheme.typography.bodySmall,
        )
        if (waiting > 0) TextButton({ scope.launch { model.sync() } }, Modifier.testTag("sync:now")) { Text("Send now") }
    }
}

@Composable
private fun DayFigures(
    model: AppModel,
    b: Beat,
    tracking: Tracking,
) {
    val asBar by model.progressBar.collectAsState()
    val now by model.history.now.collectAsState()
    val earnings by model.history.earnings.collectAsState()
    val t = b.today
    val worked = t.activeMs + t.offComputerMs + tracking.openActiveMs
    Section("Today's time") {
        val target = if (t.targetMs > 0) "of ${Dates.hours(t.targetMs)}" else "no target today"
        Progress(Figures.progress(worked, t.targetMs), Dates.hours(worked), target, asBar)
        t.dayOff?.let { Text("Day off: ${it.name ?: it.kind}") }
        Tiles(
            listOfNotNull(
                Figure("Active", Dates.hours(t.activeMs + tracking.openActiveMs)),
                Figure("Idle", Dates.hours(t.idleMs)),
                Figure("Left", Dates.hours((t.targetMs - worked).coerceAtLeast(0))),
                Figure("Away, approved", Dates.hours(t.offComputerMs)),
                earnings?.takeIf { it.rate != null }?.let { Figure("Earned today", "${it.today.amount} ${it.currency}") },
            ),
        )
        val at = model.platform.now()
        BarChart(Figures.dayBars(now?.sessions.orEmpty(), at, model.platform.utcOffsetMs(at)), "today:chart") { "Up to ${Dates.hours(it)} an hour" }
    }
}

@Composable
private fun AttendanceForm(
    model: AppModel,
    a: Attendance,
) {
    val scope = rememberCoroutineScope()
    var status by remember { mutableStateOf("") }
    var note by remember { mutableStateOf("") }
    var withPlace by remember { mutableStateOf(false) }
    var errors by remember { mutableStateOf<FieldErrors>(emptyMap()) }
    Section("Mark your attendance") {
        Text("Your organization asks you to mark how you work today before recording.")
        Choices(a.statuses, status, "attendance") { status = it }
        errors["status"]?.let { Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.testTag("attendance:status:error")) }
        Field("Note (optional)", note, { note = it }, "attendance:note", errors["note"])
        if (a.place) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Add the place where I am", Modifier.weight(1f))
                Switch(withPlace, { withPlace = it }, Modifier.testTag("attendance:place"))
            }
        }
        errors["place"]?.let {
            Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.testTag("attendance:place:error"))
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TextButton(model.platform::openAppSettings, Modifier.testTag("attendance:place:settings")) { Text("Open the settings") }
                TextButton({
                    withPlace = false
                    scope.launch { errors = model.markAttendance(status, note) }
                }, Modifier.testTag("attendance:place:without")) { Text("Mark without a place") }
            }
        }
        FormProblem(errors)
        Button({ scope.launch { errors = model.markAttendance(status, note, withPlace) } }, Modifier.testTag("attendance:submit")) { Text("Mark") }
    }
}

@Composable
private fun PresenceForm(
    model: AppModel,
    presence: Presence,
) {
    val scope = rememberCoroutineScope()
    var note by remember { mutableStateOf(presence.note) }
    var errors by remember { mutableStateOf<FieldErrors>(emptyMap()) }
    Section("What you are doing") {
        Choices(AppModel.PRESENCE.map { Option(it, cap(it)) }, presence.state, "presence") { s ->
            scope.launch { errors = model.setPresence(s, note) }
        }
        Field("Note (optional)", note, { note = it }, "presence:note", errors["note"])
        FormProblem(errors)
        Text("Anything but Working pauses recording; Working goes on.", style = MaterialTheme.typography.bodySmall)
    }
}

/** Where the person was today, as the portal keeps it; nothing when it keeps nothing. */
@Composable
private fun TodayPlaces(model: AppModel) {
    val places by model.places.today.collectAsState()
    if (places.isEmpty()) return
    Section("Today's places") {
        PlacePlan(places)
        places.forEach { p ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                val at = Calendar.clock(p.at, model.platform.utcOffsetMs(p.at))
                val what = if (p.kind == "attendance") "attendance" else "while recording"
                Text("$at, $what, within ${p.accuracy.toInt()} m", Modifier.weight(1f).testTag("place:${p.id}"), style = MaterialTheme.typography.bodySmall)
                TextButton({ model.platform.openUrl(mapUrl(p.latitude, p.longitude)) }, Modifier.testTag("place:${p.id}:map")) { Text("Map") }
            }
        }
    }
}

/** Why recording paused, after the word "Paused". */
private val PAUSED =
    mapOf(
        "you" to " by you",
        "idle" to ": the phone was not in use",
        "presence" to " while you are away",
        "offline" to ": no connection for a day",
        "capture" to ": the screen capture was stopped",
    )
