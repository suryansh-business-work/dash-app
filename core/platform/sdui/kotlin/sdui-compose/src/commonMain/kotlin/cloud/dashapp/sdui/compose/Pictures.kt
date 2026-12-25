package cloud.dashapp.sdui.compose

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.decodeToImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import cloud.dashapp.sdui.Node
import cloud.dashapp.sdui.Qr
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlin.math.floor

/** The pictures of `image` nodes: the last used ones stay in memory, up to [limit] bytes of pixels. Used from one thread. */
class Pictures(
    private val client: SduiClient,
    private val limit: Long = LIMIT,
    private val decode: (ByteArray) -> ImageBitmap = { it.decodeToImageBitmap() },
) {
    /** The longest unused one first. */
    private val shown = LinkedHashMap<String, ImageBitmap>()

    /** The picture at [url] if it is still here. */
    fun kept(url: String): ImageBitmap? = shown.remove(url)?.also { shown[url] = it }

    /** Fetches the picture at [url]; null when it does not come, is none, or is neither https nor of the portal's API. */
    suspend fun load(url: String): ImageBitmap? {
        if (!url.startsWith("https://") && !url.startsWith("/api/")) return null
        val picture =
            try {
                client.picture(url)?.let { withContext(Dispatchers.Default) { decode(it) } }
            } catch (e: CancellationException) {
                throw e
            } catch (
                @Suppress("TooGenericExceptionCaught", "SwallowedException") e: Exception,
            ) {
                null
            } ?: return null
        shown.remove(url)
        shown[url] = picture
        while (shown.values.sumOf { it.size } > limit) shown.remove(shown.keys.first())
        return picture
    }

    private val ImageBitmap.size: Long get() = width.toLong() * height * PIXEL

    private companion object {
        const val PIXEL = 4
        const val LIMIT = 32L * 1024 * 1024
    }
}

private const val RATIO = 4.0 / 3

/** A picture in a frame that keeps its place while it loads, and says what it would have shown when it does not come. */
@Composable
internal fun ImageNode(
    n: Node,
    s: RenderScope,
) {
    val p = LocalDashPalette.current
    val url = n.string("url").orEmpty()
    val alt = n.string("alt").orEmpty()
    val ratio = (n.double("ratio")?.takeIf { it > 0 } ?: RATIO).toFloat()
    key(url, s.pictures) {
        var picture by remember { mutableStateOf(s.pictures.kept(url)) }
        var failed by remember { mutableStateOf(false) }
        LaunchedEffect(Unit) {
            if (picture == null) picture = s.pictures.load(url)
            failed = picture == null
        }
        val said =
            Modifier.semantics {
                contentDescription = alt
                role = Role.Image
            }
        Box(
            Modifier
                .fillMaxWidth()
                .aspectRatio(ratio)
                .clip(RoundedCornerShape(8.dp))
                .background(p.raised)
                .testTag("image:$url")
                .then(if (failed) Modifier else said),
            contentAlignment = Alignment.Center,
        ) {
            val scale = if (n.string("fit") == "contain") ContentScale.Fit else ContentScale.Crop
            picture?.let { Image(it, null, Modifier.fillMaxSize(), contentScale = scale) }
            if (failed) Label(alt, p.textMuted, Modifier.padding(16.dp))
        }
    }
}

private val THUMB = 48.dp

/** The small picture of a list's row. It keeps its place, and says nothing: the row's title does. */
@Composable
internal fun Thumb(
    url: String,
    pictures: Pictures,
    modifier: Modifier = Modifier,
) = key(url, pictures) {
    var picture by remember { mutableStateOf(pictures.kept(url)) }
    LaunchedEffect(Unit) { if (picture == null) picture = pictures.load(url) }
    Box(modifier.size(THUMB).clip(RoundedCornerShape(4.dp)).background(LocalDashPalette.current.raised).testTag("thumb:$url")) {
        picture?.let { Image(it, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop) }
    }
}

private val CODE = 240.dp

/** The empty border a scanner needs, in squares. */
private const val QUIET = 4

/** A QR code with its label under it; a text that is too long for one is written out. */
@Composable
internal fun QrNode(n: Node) {
    val p = LocalDashPalette.current
    val text = n.string("text").orEmpty()
    val code = remember(text) { Qr.encode(text) }
    Column(
        Modifier.fillMaxWidth().semantics(mergeDescendants = true) { if (code != null) role = Role.Image },
        verticalArrangement = Arrangement.spacedBy(8.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        if (code == null) {
            Label(text, p.text)
        } else {
            // Black on white in the dark theme too: a scanner reads the contrast.
            val paper = Modifier.clip(RoundedCornerShape(4.dp)).background(Color.White)
            Canvas(Modifier.widthIn(max = CODE).fillMaxWidth().aspectRatio(1f).then(paper).testTag("qr")) {
                // Whole pixels, or thin lines show between the squares.
                val square = floor(size.width / (code.size + 2 * QUIET)).coerceAtLeast(1f)
                val start = floor((size.width - square * code.size) / 2)
                code.forEachIndexed { y, row ->
                    row.forEachIndexed { x, dark ->
                        if (dark) drawRect(Color.Black, Offset(start + x * square, start + y * square), Size(square, square))
                    }
                }
            }
        }
        Label(n.string("label").orEmpty(), p.textSecondary)
    }
}

@Composable
private fun Label(
    text: String,
    color: Color,
    modifier: Modifier = Modifier,
) = Text(text, modifier, color, textAlign = TextAlign.Center, style = MaterialTheme.typography.bodySmall)
