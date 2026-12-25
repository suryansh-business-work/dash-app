package cloud.dashapp.sdui.compose

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import cloud.dashapp.sdui.Action
import cloud.dashapp.sdui.ChatMessage
import cloud.dashapp.sdui.ListItem
import cloud.dashapp.sdui.Node
import cloud.dashapp.sdui.Phrase
import cloud.dashapp.sdui.asText
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

private const val SEARCH_DEBOUNCE_MS = 250L

@Composable
internal fun ListNode(
    n: Node,
    s: RenderScope,
) {
    val loader = remember(n) { ListLoader(n, s.store, s.client, s.words) }
    val view by loader.view.collectAsState()
    val launcher = rememberCoroutineScope()
    LaunchedEffect(loader) {
        var first = true
        s.store.watch(loader.watched).collectLatest {
            if (!first) delay(SEARCH_DEBOUNCE_MS) // typing or picking a filter: wait for a pause
            first = false
            loader.load()
        }
    }
    LaunchedEffect(loader) { s.bus.on(loader.refreshOn).collect { loader.load() } }

    Column(Modifier.fillMaxWidth().testTag("list:${n.id ?: loader.url}"), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        ListControls(n, s)
        view.error?.let { Text(it, color = LocalDashPalette.current.error, style = MaterialTheme.typography.bodySmall) }
        if (view.items.isEmpty() && view.page > 0 && !view.loading) {
            val none = n.string("empty") ?: s.words(Phrase.NothingHere)
            Text(none, color = LocalDashPalette.current.textMuted, modifier = Modifier.padding(vertical = 12.dp))
        }
        if (view.items.isNotEmpty()) {
            Panel {
                view.items.forEachIndexed { i, item ->
                    if (i > 0) HorizontalDivider(color = LocalDashPalette.current.border)
                    ItemRow(item, s.pictures) { launcher.launch { s.runner.run(item.onClick) } }
                }
            }
        }
        when {
            view.loading -> CircularProgressIndicator(Modifier.size(20.dp))
            view.hasMore -> TextButton(onClick = { launcher.launch { loader.load(more = true) } }) { Text(s.words(Phrase.LoadMore)) }
        }
    }
}

@Composable
private fun ListControls(
    n: Node,
    s: RenderScope,
) {
    val search = n.obj("search")
    val filters = n.array("filters")?.mapNotNull { it as? JsonObject } ?: emptyList()
    if (search == null && filters.isEmpty()) return
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        search?.get("bind")?.asText()?.let { bind ->
            OutlinedTextField(
                value = s.value(bind).asText(),
                onValueChange = { s.store[bind] = JsonPrimitive(it) },
                placeholder = { Text(search["placeholder"]?.asText() ?: s.words(Phrase.Search)) },
                singleLine = true,
                modifier = Modifier.weight(1f).testTag("search:$bind"),
            )
        }
        filters.forEach { f ->
            val bind = f["bind"]?.asText() ?: return@forEach
            val choices =
                (f["options"] as? kotlinx.serialization.json.JsonArray)?.mapNotNull { o ->
                    (o as? JsonObject)?.let { (it["value"]?.asText() ?: "") to (it["label"]?.asText() ?: "") }
                } ?: emptyList()
            Picker(f["label"]?.asText().orEmpty(), choices, s.value(bind).asText(), "filter:$bind") { s.store[bind] = JsonPrimitive(it) }
        }
    }
}

@Composable
private fun ItemRow(
    item: ListItem,
    pictures: Pictures,
    onClick: () -> Unit,
) {
    val p = LocalDashPalette.current
    val m = if (item.onClick.isEmpty()) Modifier else Modifier.clickable(onClick = onClick)
    Row(m.fillMaxWidth().testTag("item:${item.id}").padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        item.image?.let { Thumb(it, pictures, Modifier.padding(end = 12.dp)) }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(item.title, fontWeight = FontWeight.SemiBold, style = MaterialTheme.typography.bodyMedium)
                item.badge?.let { ToneBadge(it.text, it.tone) }
            }
            item.subtitle?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = p.textSecondary) }
            if (item.meta.isNotEmpty()) {
                Text(item.meta.joinToString(" · "), style = MaterialTheme.typography.bodySmall, color = p.textMuted)
            }
            item.progress?.let { v ->
                LinearProgressIndicator(progress = { v.toFloat().coerceIn(0f, 1f) }, modifier = Modifier.fillMaxWidth().padding(top = 4.dp))
            }
        }
        item.trailing?.let {
            Text(it, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium, modifier = Modifier.padding(start = 12.dp))
        }
    }
}

@Composable
internal fun ChatNode(
    n: Node,
    s: RenderScope,
) {
    val loader = remember(n) { ChatLoader(n, s.client) }
    val thread by loader.thread.collectAsState()
    val launcher = rememberCoroutineScope()
    LaunchedEffect(loader) { loader.load() }
    LaunchedEffect(loader) { s.bus.on(loader.refreshOn).collect { loader.load() } }

    Column(Modifier.fillMaxWidth().testTag("chat"), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        val messages = thread?.messages ?: emptyList()
        if (thread != null && messages.isEmpty()) {
            Text(s.words(Phrase.NoMessages), color = LocalDashPalette.current.textMuted)
        }
        messages.forEach { Bubble(it, s.words(Phrase.Team)) }
        val bind = loader.bind
        val sendUrl = loader.sendUrl
        if (bind != null && sendUrl != null && thread?.canSend != false) {
            val busy = s.value(loader.busy).let { it is JsonPrimitive && it.content == "true" }
            val draft = s.value(bind).asText()
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = draft,
                    onValueChange = { s.store[bind] = JsonPrimitive(it) },
                    placeholder = { Text(n.string("placeholder") ?: s.words(Phrase.WriteMessage)) },
                    modifier = Modifier.weight(1f).testTag("field:$bind"),
                    maxLines = 5,
                )
                TextButton(
                    enabled = draft.isNotBlank() && !busy,
                    onClick = {
                        launcher.launch {
                            s.runner.run(listOf(sendAction(sendUrl, bind, loader.busy)))
                            loader.load()
                        }
                    },
                    modifier = Modifier.testTag("chat:send"),
                ) { Text(s.words(Phrase.Send)) }
            }
        }
    }
}

/** Posts `{ body }` from [bind] and clears it once sent. */
fun sendAction(
    url: String,
    bind: String,
    busy: String?,
): Action =
    Action.Request(
        method = "POST",
        url = url,
        body = JsonObject(mapOf("body" to JsonPrimitive("${cloud.dashapp.sdui.SIGNAL_REF}$bind"))),
        busy = busy,
        onSuccess = listOf(Action.Set(bind, JsonPrimitive(""))),
    )

@Composable
private fun Bubble(
    m: ChatMessage,
    team: String,
) {
    val p = LocalDashPalette.current
    Box(Modifier.fillMaxWidth(), contentAlignment = if (m.mine) Alignment.CenterEnd else Alignment.CenterStart) {
        Surface(
            color = if (m.mine) p.accentSoft else if (m.role == "team") p.violetSoft else p.raised,
            shape = RoundedCornerShape(10.dp),
            border = BorderStroke(1.dp, p.border),
            modifier = Modifier.widthIn(max = 520.dp),
        ) {
            Column(Modifier.padding(horizontal = 12.dp, vertical = 8.dp)) {
                Text(
                    if (m.role == "team") "${m.authorName} · $team" else m.authorName,
                    style = MaterialTheme.typography.labelSmall,
                    color = p.textMuted,
                )
                Text(m.body, style = MaterialTheme.typography.bodyMedium, color = p.text)
                Text(m.at.take(DATE_TIME).replace('T', ' '), style = MaterialTheme.typography.labelSmall, color = p.textMuted)
            }
        }
    }
}

private const val DATE_TIME = 16
