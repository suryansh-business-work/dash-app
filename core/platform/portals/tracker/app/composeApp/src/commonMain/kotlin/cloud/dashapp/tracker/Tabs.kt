package cloud.dashapp.tracker

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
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
import cloud.dashapp.sdui.compose.ThemeMode
import kotlinx.coroutines.launch

/** Choice chips; [selected] is the value of the chosen one. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Choices(
    options: List<Option>,
    selected: String?,
    tag: String,
    onPick: (String) -> Unit,
) = FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
    options.forEach { o ->
        FilterChip(o.value == selected, { onPick(o.value) }, { Text(o.label) }, Modifier.testTag("$tag:${o.value}"))
    }
}

private fun cap(s: String) = s.replaceFirstChar { it.uppercase() }

/** Today: recording, project and task, presence, attendance and the day's figures. */
@Composable
fun TodayTab(model: AppModel) {
    val scope = rememberCoroutineScope()
    val beat by model.beat.collectAsState()
    val tracking by model.tracking.collectAsState()
    val status by model.status.collectAsState()
    val projects by model.projects.collectAsState()
    val attendance by model.attendance.collectAsState()
    var project by remember { mutableStateOf(tracking.project) }
    var task by remember { mutableStateOf(tracking.task) }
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
        attendance?.takeIf { it.asked && !it.marked }?.let { AttendanceForm(model, it) }
        Section("Tracking") {
            Text(
                when (tracking.state) {
                    RecState.Recording -> "Recording"
                    RecState.Paused -> "Paused" + (tracking.pauseReason?.let { " ($it)" } ?: "")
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
                    RecState.Recording ->
                        Button({ scope.launch { model.stopTracking() } }, Modifier.testTag("track:stop")) { Text("Stop") }
                    RecState.Paused -> {
                        Button({ scope.launch { model.resume() } }, Modifier.testTag("track:resume")) { Text("Resume") }
                        OutlinedButton({ scope.launch { model.stopTracking() } }, Modifier.testTag("track:stop")) { Text("Stop") }
                    }
                    RecState.Stopped ->
                        Button({ scope.launch { model.startTracking(project, task) } }, Modifier.testTag("track:start")) { Text("Start") }
                }
            }
        }
        PresenceForm(model, b.presence)
        Section("Today's time") {
            val t = b.today
            Text("Worked ${Dates.hours(t.activeMs + t.offComputerMs + tracking.openActiveMs)} of ${Dates.hours(t.targetMs)}")
            Text("Idle ${Dates.hours(t.idleMs)}", style = MaterialTheme.typography.bodySmall)
            t.dayOff?.let { Text("Day off: ${it.name ?: it.kind}") }
        }
        b.notices.filterNot { it.seen }.forEach { n ->
            Section(n.title.ifEmpty { "Notice" }) {
                Text(n.text)
                TextButton({ scope.launch { model.seen(n.id) } }, Modifier.testTag("notice:${n.id}")) { Text("Got it") }
            }
        }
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
    var errors by remember { mutableStateOf<FieldErrors>(emptyMap()) }
    Section("Mark your attendance") {
        Text("Your organization asks you to mark how you work today before recording.")
        Choices(a.statuses, status, "attendance") { status = it }
        errors["status"]?.let { Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.testTag("attendance:status:error")) }
        Field("Note (optional)", note, { note = it }, "attendance:note", errors["note"])
        FormProblem(errors)
        Button({ scope.launch { errors = model.markAttendance(status, note) } }, Modifier.testTag("attendance:submit")) { Text("Mark") }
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
    Section("Where you are") {
        Choices(AppModel.PRESENCE.map { Option(it, cap(it)) }, presence.state, "presence") { s ->
            scope.launch { errors = model.setPresence(s, note) }
        }
        Field("Note (optional)", note, { note = it }, "presence:note", errors["note"])
        FormProblem(errors)
        Text("Anything but Working pauses recording; Working goes on.", style = MaterialTheme.typography.bodySmall)
    }
}

/** Records: the sessions and screenshots of a day, with delete while the organization allows it. */
@Composable
fun RecordsTab(model: AppModel) {
    val scope = rememberCoroutineScope()
    val day by model.day.collectAsState()
    val beat by model.beat.collectAsState()
    LaunchedEffect(Unit) { model.loadDay() }
    Page("Records") {
        val d = day
        if (d == null) {
            Text("Nothing to show yet.")
            return@Page
        }
        Text("${d.day.day}: worked ${Dates.hours(d.day.workedMs)}", modifier = Modifier.testTag("records:day"))
        d.attendance?.let { Text("Attendance: ${it.label}") }
        Section("Sessions") {
            if (d.sessions.isEmpty()) Text("No sessions on this day.")
            d.sessions.forEach { s ->
                Text("${s.project ?: "No project"}${s.task?.let { " / $it" } ?: ""}: ${Dates.hours(s.activeMs)}", modifier = Modifier.testTag("session:${s.id}"))
            }
        }
        Section("Screenshots") {
            if (beat?.settings?.screenshots?.inApp == false) Text("Your organization shows screenshots only on your page in the portal.")
            if (d.screenshots.isEmpty()) Text("No screenshots on this day.")
            val now = model.platform.now()
            d.screenshots.forEach { s ->
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        "Screenshot" + (s.activity?.let { ", $it% active" } ?: "") + (if (s.blurred) ", blurred" else ""),
                        Modifier.weight(1f).testTag("shot:${s.id}"),
                    )
                    if ((s.deletableUntil ?: 0) > now) {
                        TextButton({ scope.launch { model.deleteShot(s.id) } }, Modifier.testTag("shot:${s.id}:delete")) { Text("Delete") }
                    }
                }
            }
        }
        TextButton(model::openPortal, Modifier.testTag("records:portal")) { Text("Open my page in the portal") }
    }
}

/** Report: the days of a month against their target, the totals and earnings. */
@Composable
fun ReportTab(model: AppModel) {
    val scope = rememberCoroutineScope()
    val month by model.month.collectAsState()
    val earnings by model.earnings.collectAsState()
    LaunchedEffect(Unit) { model.loadMonth() }
    Page("Report") {
        Row(verticalAlignment = Alignment.CenterVertically) {
            TextButton({ scope.launch { model.loadMonth(-1) } }, Modifier.testTag("report:prev")) { Text("‹") }
            Text(model.reportMonth.take(7), Modifier.testTag("report:month"))
            TextButton({ scope.launch { model.loadMonth(1) } }, Modifier.testTag("report:next")) { Text("›") }
        }
        month?.let { m ->
            Section("Month") {
                Text("Worked ${Dates.hours(m.total.workedMs)} of ${Dates.hours(m.total.targetMs)}", modifier = Modifier.testTag("report:total"))
                if (m.total.missingMs > 0) Text("Missing ${Dates.hours(m.total.missingMs)}")
                m.total.activity?.let { Text("Activity $it%") }
            }
            Section("Days") {
                m.days.filter { it.status != "future" }.forEach { d ->
                    Text("${d.day}  ${Dates.hours(d.workedMs)} / ${Dates.hours(d.targetMs)}  ${d.name ?: d.status}", modifier = Modifier.testTag("report:${d.day}"))
                }
            }
        }
        earnings?.takeIf { it.rate != null }?.let { e ->
            Section("Earnings") {
                Text("Today ${e.today.amount} ${e.currency}", modifier = Modifier.testTag("earnings"))
                Text("This month ${e.month.amount} ${e.currency}")
            }
        }
    }
}

/** Messages with the people who manage the person's time, notices, and off-computer time. */
@Composable
fun MessagesTab(model: AppModel) {
    val scope = rememberCoroutineScope()
    val messages by model.messages.collectAsState()
    val notices by model.notices.collectAsState()
    val claims by model.claims.collectAsState()
    val beat by model.beat.collectAsState()
    var text by remember { mutableStateOf("") }
    var errors by remember { mutableStateOf<FieldErrors>(emptyMap()) }
    LaunchedEffect(Unit) {
        model.loadMessages()
        model.loadClaims()
    }
    Page("Messages") {
        Section("Conversation") {
            if (messages.messages.isEmpty()) Text("No messages yet.")
            messages.messages.forEach { m ->
                Text((if (m.from == "me") "You" else m.name.ifEmpty { "Manager" }) + ": " + m.text, modifier = Modifier.testTag("message:${m.id}"))
            }
            Field("Message", text, { text = it }, "message:text", errors["text"], singleLine = false)
            Button(
                {
                    scope.launch {
                        errors = model.sendMessage(text)
                        if (errors.isEmpty()) text = ""
                    }
                },
                Modifier.testTag("message:send"),
            ) { Text("Send") }
        }
        if (notices.isNotEmpty()) {
            Section("Notices") { notices.forEach { Text("${it.title}: ${it.text}", modifier = Modifier.testTag("notices:${it.id}")) } }
        }
        val off = beat?.settings?.offComputer
        if (off != null && off.enabled) TimeAway(model, off, claims, beat?.today?.day.orEmpty())
    }
}

@Composable
private fun TimeAway(
    model: AppModel,
    off: OffComputer,
    claims: List<Claim>,
    today: String,
) {
    val scope = rememberCoroutineScope()
    var day by remember { mutableStateOf(today) }
    var from by remember { mutableStateOf("") }
    var minutes by remember { mutableStateOf("") }
    var reason by remember { mutableStateOf("") }
    var note by remember { mutableStateOf("") }
    var errors by remember { mutableStateOf<FieldErrors>(emptyMap()) }
    Section("Time away from the phone") {
        Text("A meeting or a visit counts once somebody approves it.", style = MaterialTheme.typography.bodySmall)
        Field("Day", day, { day = it }, "claim:day", errors["day"])
        Field("From (optional, like 14:30)", from, { from = it }, "claim:from", errors["from"])
        Field("Minutes", minutes, { minutes = it }, "claim:minutes", errors["minutes"])
        Choices(off.reasons, reason, "claim:reason") { reason = it }
        errors["reason"]?.let { Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.testTag("claim:reason:error")) }
        Field("What it was", note, { note = it }, "claim:note", errors["note"], singleLine = false)
        FormProblem(errors)
        Button(
            {
                scope.launch {
                    errors = model.addClaim(day, from, minutes, reason, note)
                    if (errors.isEmpty()) {
                        minutes = ""
                        note = ""
                    }
                }
            },
            Modifier.testTag("claim:submit"),
        ) { Text("Ask for it") }
        claims.forEach { c ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("${c.day} ${c.minutes} min: ${cap(c.status)}", modifier = Modifier.testTag("claim:${c.id}"))
                    Text(c.note, style = MaterialTheme.typography.bodySmall)
                }
                if (c.status == "pending") {
                    TextButton({ scope.launch { model.withdrawClaim(c.id) } }, Modifier.testTag("claim:${c.id}:withdraw")) { Text("Withdraw") }
                }
            }
        }
    }
}

/** Settings: what this phone records, time zone, theme, capture sound, updates, consent and sign-out. */
@Composable
fun SettingsTab(model: AppModel) {
    val scope = rememberCoroutineScope()
    val beat by model.beat.collectAsState()
    val theme by model.theme.collectAsState()
    val sound by model.sound.collectAsState()
    val update by model.update.collectAsState()
    var zone by remember { mutableStateOf(beat?.person?.timeZone.orEmpty()) }
    var errors by remember { mutableStateOf<FieldErrors>(emptyMap()) }
    Page("Settings") {
        beat?.let { b -> Text("${b.person.name} · ${b.org.name}", modifier = Modifier.testTag("settings:who")) }
        Section("What this phone records") { RecordLines(model.platform.capabilities, beat?.settings) }
        Section("Time zone") {
            Field("Time zone (empty: this phone's)", zone, { zone = it }, "settings:zone", errors["timeZone"])
            Button({ scope.launch { errors = model.setTimeZone(zone) } }, Modifier.testTag("settings:zone:save")) { Text("Save") }
        }
        Section("Look") {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                ThemeMode.entries.forEach { m ->
                    FilterChip(m == theme, { model.setTheme(m) }, { Text(m.name) }, Modifier.testTag("theme:${m.name}"))
                }
            }
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
                Text("Capture sound on this phone", Modifier.weight(1f))
                Switch(sound, model::setSound, Modifier.testTag("settings:sound"))
            }
        }
        Section("Updates") {
            update?.let { u ->
                Text(
                    if (u.available) "Version ${u.version} is available." else "This is the newest version.",
                    modifier = Modifier.testTag("settings:update"),
                )
                if (u.available) {
                    TextButton({ model.platform.openUrl(u.file?.url?.ifEmpty { null } ?: u.downloadsUrl) }) { Text("Get it") }
                }
            }
            Button({ scope.launch { model.checkUpdate() } }, Modifier.testTag("settings:check")) { Text("Check for updates") }
        }
        Section("Consent") {
            Text("You can withdraw your consent at any time: recording stops at once.")
            OutlinedButton({ scope.launch { model.withdraw() } }, Modifier.testTag("settings:withdraw")) { Text("Withdraw consent") }
        }
        Button({ scope.launch { model.signOut() } }, Modifier.testTag("signout")) { Text("Sign out") }
    }
}
