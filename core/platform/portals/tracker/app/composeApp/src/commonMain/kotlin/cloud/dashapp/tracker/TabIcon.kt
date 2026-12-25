package cloud.dashapp.tracker

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.material3.LocalContentColor
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.dp

/** The picture of a tab, drawn in the colour the bar gives it: the label under it says the name. */
@Composable
fun TabIcon(tab: Tab) {
    val color = LocalContentColor.current
    Canvas(Modifier.size(22.dp)) {
        when (tab) {
            Tab.Today -> clock(color)
            Tab.Records -> rows(color)
            Tab.Report -> bars(color)
            Tab.Messages -> bubble(color)
            Tab.Settings -> sliders(color)
        }
    }
}

/** A line between two points given in parts of the picture. */
@Suppress("LongParameterList")
private fun DrawScope.stroke(
    color: Color,
    x1: Float,
    y1: Float,
    x2: Float,
    y2: Float,
) = drawLine(color, Offset(x1 * size.width, y1 * size.height), Offset(x2 * size.width, y2 * size.height), WIDTH.dp.toPx(), StrokeCap.Round)

@Suppress("MagicNumber") // shares of the picture
private fun DrawScope.clock(color: Color) {
    drawCircle(color, size.minDimension * 0.42f, style = Stroke(WIDTH.dp.toPx()))
    stroke(color, 0.5f, 0.5f, 0.5f, 0.26f)
    stroke(color, 0.5f, 0.5f, 0.66f, 0.6f)
}

@Suppress("MagicNumber")
private fun DrawScope.rows(color: Color) =
    listOf(0.24f, 0.5f, 0.76f).forEach { y ->
        stroke(color, 0.12f, y, 0.14f, y)
        stroke(color, 0.34f, y, 0.9f, y)
    }

@Suppress("MagicNumber")
private fun DrawScope.bars(color: Color) = listOf(0.2f to 0.55f, 0.5f to 0.16f, 0.8f to 0.36f).forEach { (x, y) -> stroke(color, x, 0.86f, x, y) }

@Suppress("MagicNumber")
private fun DrawScope.bubble(color: Color) {
    val box = Size(size.width * 0.84f, size.height * 0.6f)
    drawRoundRect(color, Offset(size.width * 0.08f, size.height * 0.14f), box, CornerRadius(4.dp.toPx()), Stroke(WIDTH.dp.toPx()))
    stroke(color, 0.3f, 0.76f, 0.3f, 0.92f)
    stroke(color, 0.3f, 0.92f, 0.48f, 0.76f)
}

@Suppress("MagicNumber")
private fun DrawScope.sliders(color: Color) =
    listOf(0.24f to 0.66f, 0.5f to 0.32f, 0.76f to 0.58f).forEach { (y, x) ->
        stroke(color, 0.08f, y, 0.92f, y)
        drawCircle(color, size.minDimension * 0.1f, Offset(x * size.width, y * size.height))
    }

private const val WIDTH = 1.8f
