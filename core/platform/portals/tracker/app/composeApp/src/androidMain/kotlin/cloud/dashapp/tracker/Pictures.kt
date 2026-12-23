package cloud.dashapp.tracker

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Rect
import java.io.ByteArrayOutputStream

/** Turns a screen frame (and a camera still) into the picture the organization asked for: sized, blurred, encoded. */
object Pictures {
    private const val THUMB = 480
    private const val THUMB_QUALITY = 60
    private const val THUMB_LIMIT = 60_000
    private const val BLUR_SCALE = 24
    private const val CORNER_SHARE = 5
    private const val MARGIN = 16

    fun compose(
        screen: Bitmap,
        still: Bitmap?,
        spec: ShotSpec,
    ): Shot {
        var picture = scale(screen, spec.maxWidth.coerceAtLeast(1)).copy(Bitmap.Config.ARGB_8888, true)
        if (spec.blur) picture = blur(picture)
        val webcam = still != null && spec.webcamCorner != null
        if (still != null && spec.webcamCorner != null) corner(picture, still, spec.webcamCorner)
        val bytes = jpeg(picture, spec.quality.coerceIn(1, 100))
        var thumbQuality = THUMB_QUALITY
        var thumb = jpeg(scale(picture, THUMB), thumbQuality)
        while (thumb.size > THUMB_LIMIT && thumbQuality > 10) {
            thumbQuality -= 10
            thumb = jpeg(scale(picture, THUMB), thumbQuality)
        }
        return Shot(bytes, picture.width, picture.height, thumb, spec.blur, webcam)
    }

    private fun scale(
        b: Bitmap,
        maxWidth: Int,
    ): Bitmap = if (b.width <= maxWidth) b else Bitmap.createScaledBitmap(b, maxWidth, b.height * maxWidth / b.width, true)

    /** Down to a few pixels and back: text cannot be read any more. Done before anything leaves the phone. */
    private fun blur(b: Bitmap): Bitmap {
        val small = Bitmap.createScaledBitmap(b, (b.width / BLUR_SCALE).coerceAtLeast(1), (b.height / BLUR_SCALE).coerceAtLeast(1), true)
        return Bitmap.createScaledBitmap(small, b.width, b.height, true).copy(Bitmap.Config.ARGB_8888, true)
    }

    private fun corner(
        picture: Bitmap,
        still: Bitmap,
        where: String,
    ) {
        val w = picture.width / CORNER_SHARE
        val h = still.height * w / still.width.coerceAtLeast(1)
        val left = if (where.endsWith("left")) MARGIN else picture.width - w - MARGIN
        val top = if (where.startsWith("top")) MARGIN else picture.height - h - MARGIN
        Canvas(picture).drawBitmap(still, null, Rect(left, top, left + w, top + h), null)
    }

    private fun jpeg(
        b: Bitmap,
        quality: Int,
    ): ByteArray = ByteArrayOutputStream().use { out -> b.compress(Bitmap.CompressFormat.JPEG, quality, out).let { out.toByteArray() } }
}
