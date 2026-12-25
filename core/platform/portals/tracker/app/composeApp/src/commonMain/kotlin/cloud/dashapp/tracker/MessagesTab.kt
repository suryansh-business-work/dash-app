package cloud.dashapp.tracker

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.material3.Button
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

/** Messages with the people who manage the person's time, the notices of the organization, and time away, each on its own. */
@Composable
fun MessagesTab(model: AppModel) {
    val claims by model.claims.collectAsState()
    val beat by model.beat.collectAsState()
    var part by remember { mutableStateOf("chat") }
    LaunchedEffect(Unit) {
        model.loadMessages()
        model.loadClaims()
    }
    val off = beat?.settings?.offComputer?.takeIf { it.enabled }
    val parts = listOfNotNull(Option("chat", "Conversation"), Option("notices", "Notices"), off?.let { Option("away", "Time away") })
    Page("Messages") {
        Choices(parts, part, "messages") { part = it }
        when {
            part == "notices" -> NoticeList(model)
            part == "away" && off != null -> TimeAway(model, off, claims, beat?.today?.day.orEmpty())
            else -> Conversation(model)
        }
    }
}

@Composable
private fun NoticeList(model: AppModel) {
    val notices by model.notices.collectAsState()
    if (notices.isEmpty()) Text("No notices yet.")
    notices.forEach { n -> Section(n.title.ifEmpty { "Notice" }) { Text(n.text, modifier = Modifier.testTag("notices:${n.id}")) } }
}

@Composable
private fun Conversation(model: AppModel) {
    val scope = rememberCoroutineScope()
    val messages by model.messages.collectAsState()
    var text by remember { mutableStateOf("") }
    var errors by remember { mutableStateOf<FieldErrors>(emptyMap()) }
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
}

@Composable
private fun TimeAway(
    model: AppModel,
    off: OffComputer,
    claims: List<Claim>,
    today: String,
) {
    val scope = rememberCoroutineScope()
    val projects by model.projects.collectAsState()
    var day by remember { mutableStateOf(today) }
    var from by remember { mutableStateOf("") }
    var minutes by remember { mutableStateOf("") }
    var reason by remember { mutableStateOf("") }
    var note by remember { mutableStateOf("") }
    var project by remember { mutableStateOf<String?>(null) }
    var task by remember { mutableStateOf<String?>(null) }
    var errors by remember { mutableStateOf<FieldErrors>(emptyMap()) }
    Section("Time away from the phone") {
        Text("A meeting or a visit counts once somebody approves it.", style = MaterialTheme.typography.bodySmall)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            DayPicker(day, today, "claim:day") { day = it }
            ClockPicker(from, "From (optional)", "claim:from") { from = it }
        }
        Problem(errors["day"] ?: errors["from"], "claim:day:error")
        Field("Minutes", minutes, { minutes = it }, "claim:minutes", errors["minutes"])
        Choices(off.reasons, reason, "claim:reason") { reason = it }
        Problem(errors["reason"], "claim:reason:error")
        if (projects.projects.isNotEmpty()) Text("Project (optional)", style = MaterialTheme.typography.labelMedium)
        Choices(projects.projects.map { Option(it.id, it.name) }, project, "claim:project") {
            project = if (project == it) null else it
            task = null
        }
        Choices(projects.projects.firstOrNull { it.id == project }?.tasks.orEmpty().map { Option(it.id, it.title) }, task, "claim:task") {
            task = if (task == it) null else it
        }
        Field("What it was", note, { note = it }, "claim:note", errors["note"], singleLine = false)
        FormProblem(errors)
        Button(
            {
                scope.launch {
                    errors = model.addClaim(day, from, minutes, reason, note, project, task)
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
                    val where = listOfNotNull(c.projectName, c.taskTitle).joinToString(" / ")
                    Text("${Calendar.label(c.day)}, ${c.minutes} min: ${cap(c.status)}", modifier = Modifier.testTag("claim:${c.id}"))
                    Text(listOf(where, c.note).filter { it.isNotEmpty() }.joinToString(": "), style = MaterialTheme.typography.bodySmall)
                    c.decisionNote?.takeIf { it.isNotEmpty() }?.let { Text("Answer: $it", style = MaterialTheme.typography.bodySmall) }
                }
                if (c.status == "pending") {
                    TextButton({ scope.launch { model.withdrawClaim(c.id) } }, Modifier.testTag("claim:${c.id}:withdraw")) { Text("Withdraw") }
                }
            }
        }
    }
}

@Composable
private fun Problem(
    text: String?,
    tag: String,
) {
    if (text != null) Text(text, color = MaterialTheme.colorScheme.error, modifier = Modifier.testTag(tag))
}
