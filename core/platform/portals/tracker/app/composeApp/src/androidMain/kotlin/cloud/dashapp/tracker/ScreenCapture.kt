package cloud.dashapp.tracker

import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.PixelFormat
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.Image
import android.media.ImageReader
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Handler
import android.os.HandlerThread
import android.util.Log
import kotlinx.coroutines.delay

/**
 * The screen mirrored into an [ImageReader] for one session, after the person allowed Android's capture prompt. The
 * newest frame is kept, so a screenshot is the screen as it is now even when nothing moved. Stopping the share from the
 * system (or the session ending) releases everything; the next session asks again.
 */
object ScreenCapture {
    private const val TAG = "TimeTracker"
    private const val NAME = "TimeTrackerCapture"
    private const val WAIT_STEPS = 30
    private const val WAIT_MS = 100L

    private class Live(
        val projection: MediaProjection,
        val reader: ImageReader,
        val display: VirtualDisplay,
        val thread: HandlerThread,
    )

    private val lock = Any()
    private var current: Live? = null
    private var latest: Image? = null

    val live: Boolean get() = synchronized(lock) { current != null }

    fun start(
        context: Context,
        code: Int,
        data: Intent,
    ) {
        release()
        try {
            val projection = context.getSystemService(MediaProjectionManager::class.java).getMediaProjection(code, data) ?: return
            val metrics = context.resources.displayMetrics
            val (width, height, dpi) = Triple(metrics.widthPixels, metrics.heightPixels, metrics.densityDpi)
            val thread = HandlerThread(NAME).apply { start() }
            val handler = Handler(thread.looper)
            val reader = ImageReader.newInstance(width, height, PixelFormat.RGBA_8888, 2)
            reader.setOnImageAvailableListener(::keep, handler)
            projection.registerCallback(
                object : MediaProjection.Callback() {
                    override fun onStop() = release()
                },
                handler,
            )
            val display =
                projection.createVirtualDisplay(
                    NAME,
                    width,
                    height,
                    dpi,
                    DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR,
                    reader.surface,
                    null,
                    handler,
                ) ?: throw IllegalStateException("The system gave no virtual display")
            synchronized(lock) { current = Live(projection, reader, display, thread) }
        } catch (e: RuntimeException) {
            Log.e(TAG, "Screen capture could not start", e)
            release()
        }
    }

    /** Waits up to three seconds for the service to turn the consent into a projection. */
    suspend fun awaitLive(): Boolean {
        repeat(WAIT_STEPS) {
            if (live) return true
            delay(WAIT_MS)
        }
        return live
    }

    private fun keep(reader: ImageReader) {
        val image =
            try {
                reader.acquireLatestImage()
            } catch (_: IllegalStateException) {
                null
            } ?: return
        synchronized(lock) {
            latest?.close()
            latest = image
        }
    }

    /** The screen as it is now, or null when the share was stopped. */
    fun frame(): Bitmap? =
        synchronized(lock) {
            val image = latest ?: return null
            if (current == null) return null
            val plane = image.planes[0]
            val pixelStride = plane.pixelStride
            val padding = plane.rowStride - pixelStride * image.width
            val wide = Bitmap.createBitmap(image.width + padding / pixelStride, image.height, Bitmap.Config.ARGB_8888)
            wide.copyPixelsFromBuffer(plane.buffer.rewind())
            Bitmap.createBitmap(wide, 0, 0, image.width, image.height)
        }

    fun release() {
        val ended =
            synchronized(lock) {
                latest?.close()
                latest = null
                current.also { current = null }
            } ?: return
        try {
            ended.display.release()
            ended.projection.stop()
            ended.reader.close()
        } finally {
            ended.thread.quitSafely()
        }
    }
}
