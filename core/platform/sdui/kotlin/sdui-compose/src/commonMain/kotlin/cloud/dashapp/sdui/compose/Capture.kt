package cloud.dashapp.sdui.compose

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import cloud.dashapp.sdui.Node
import cloud.dashapp.sdui.Phrase
import cloud.dashapp.sdui.Phrasebook
import cloud.dashapp.sdui.Reply
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject

/** Sends [bytes] for a `capture` node and binds the answer; the text to show when it did not work. */
internal suspend fun RenderScope.keep(
    n: Node,
    name: String,
    bytes: ByteArray,
): String? {
    val reply =
        try {
            client.upload(n.string("url").orEmpty(), name, bytes)
        } catch (e: CancellationException) {
            throw e
        } catch (
            @Suppress("TooGenericExceptionCaught", "SwallowedException") e: Exception,
        ) {
            Reply(0)
        }
    if (!reply.ok) return reply.problem.error.ifEmpty { words(Phrase.PictureNotSent) }
    n.string("bind")?.let { store[it] = reply.body }
    return null
}

/** A photo from the camera or a signature drawn on the glass, sent as soon as it is there. */
@Composable
internal fun CaptureNode(
    n: Node,
    s: RenderScope,
) {
    val bind = n.string("bind") ?: return
    val p = LocalDashPalette.current
    val done = s.value(bind) is JsonObject
    var busy by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    val launcher = rememberCoroutineScope()
    val label = n.string("label").orEmpty()

    fun send(
        name: String,
        take: suspend () -> ByteArray?,
    ) {
        busy = true
        problem = null
        launcher.launch {
            try {
                take()?.let { problem = s.keep(n, name, it) }
            } finally {
                busy = false
            }
        }
    }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (n.string("mode") == "signature") {
            SignaturePad(label, done, busy, s.words, onAgain = { s.store[bind] = JsonNull }) { strokes, size ->
                send("signature.png") { Ink.png(strokes, size.width, size.height) }
            }
        } else {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = { send("photo.jpg") { s.client.photo() } }, enabled = !busy, modifier = Modifier.testTag("capture:$bind")) {
                    Text(if (done) "✓ $label" else label)
                }
            }
        }
        (problem ?: s.fieldError(n)?.takeIf { !done })?.let { Text(it, color = p.error, style = MaterialTheme.typography.bodySmall) }
    }
}

private val PAD = 180.dp
private val PEN = 3.dp

@Composable
private fun SignaturePad(
    label: String,
    done: Boolean,
    busy: Boolean,
    words: Phrasebook,
    onAgain: () -> Unit,
    onSign: (List<List<Offset>>, IntSize) -> Unit,
) {
    val p = LocalDashPalette.current
    val strokes = remember { mutableStateListOf<List<Offset>>() }
    var size by remember { mutableStateOf(IntSize.Zero) }
    Text(if (done) "✓ $label" else label, color = p.textSecondary, style = MaterialTheme.typography.bodySmall)
    // Paper stays white and ink black in the dark theme too: that is the picture that is sent.
    Canvas(
        Modifier
            .fillMaxWidth()
            .height(PAD)
            .background(Color.White)
            .border(1.dp, p.borderStrong)
            .testTag("signature")
            .pointerInput(done, busy) {
                if (done || busy) return@pointerInput
                size = this.size
                detectDragGestures(onDragStart = { strokes.add(listOf(it)) }) { change, _ ->
                    change.consume()
                    strokes[strokes.lastIndex] = strokes.last() + change.position
                }
            },
    ) {
        strokes.forEach { line -> line.zipWithNext { a, b -> drawLine(Color.Black, a, b, PEN.toPx(), StrokeCap.Round) } }
    }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        if (!done) {
            OutlinedButton(onClick = { onSign(strokes.toList(), size) }, enabled = strokes.isNotEmpty() && !busy, modifier = Modifier.testTag("signature:keep")) {
                Text(words(Phrase.UseSignature))
            }
        }
        TextButton(
            onClick = {
                strokes.clear()
                onAgain()
            },
            enabled = strokes.isNotEmpty() && !busy,
            modifier = Modifier.testTag("signature:again"),
        ) { Text(words(Phrase.Clear)) }
    }
}
