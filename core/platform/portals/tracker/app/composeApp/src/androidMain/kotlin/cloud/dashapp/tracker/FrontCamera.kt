package cloud.dashapp.tracker

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageFormat
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.media.ImageReader
import android.os.Handler
import android.os.HandlerThread
import android.util.Log
import androidx.core.content.ContextCompat
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.withTimeoutOrNull

/**
 * One still from the front camera for the screenshot's corner: opened, one frame, closed. Never a video, never sound,
 * and only after the person allowed the camera. Null when there is no front camera or it is busy.
 */
object FrontCamera {
    private const val TAG = "TimeTracker"
    private const val WIDTH = 640
    private const val HEIGHT = 480
    private const val TIMEOUT_MS = 5_000L

    @SuppressLint("MissingPermission") // checked first
    suspend fun still(context: Context): Bitmap? {
        if (ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) return null
        val manager = context.getSystemService(CameraManager::class.java)
        val id =
            manager.cameraIdList.firstOrNull {
                manager.getCameraCharacteristics(it).get(CameraCharacteristics.LENS_FACING) == CameraCharacteristics.LENS_FACING_FRONT
            } ?: return null
        val thread = HandlerThread("TimeTrackerCamera").apply { start() }
        val handler = Handler(thread.looper)
        val reader = ImageReader.newInstance(WIDTH, HEIGHT, ImageFormat.JPEG, 1)
        val result = CompletableDeferred<Bitmap?>()
        reader.setOnImageAvailableListener({ r ->
            r.acquireLatestImage()?.use { img ->
                val buf = img.planes[0].buffer
                val bytes = ByteArray(buf.remaining()).also { buf.get(it) }
                result.complete(BitmapFactory.decodeByteArray(bytes, 0, bytes.size))
            }
        }, handler)
        var device: CameraDevice? = null
        try {
            manager.openCamera(
                id,
                object : CameraDevice.StateCallback() {
                    override fun onOpened(camera: CameraDevice) {
                        device = camera
                        shoot(camera, reader, handler, result)
                    }

                    override fun onDisconnected(camera: CameraDevice) {
                        camera.close()
                        result.complete(null)
                    }

                    override fun onError(
                        camera: CameraDevice,
                        error: Int,
                    ) {
                        camera.close()
                        result.complete(null)
                    }
                },
                handler,
            )
            return withTimeoutOrNull(TIMEOUT_MS) { result.await() }
        } catch (e: RuntimeException) {
            Log.e(TAG, "The front camera could not take a still", e)
            return null
        } finally {
            device?.close()
            reader.close()
            thread.quitSafely()
        }
    }

    @Suppress("DEPRECATION") // createCaptureSession(List<Surface>) is the one that works back to API 24
    private fun shoot(
        camera: CameraDevice,
        reader: ImageReader,
        handler: Handler,
        result: CompletableDeferred<Bitmap?>,
    ) {
        try {
            camera.createCaptureSession(
                listOf(reader.surface),
                object : CameraCaptureSession.StateCallback() {
                    override fun onConfigured(session: CameraCaptureSession) {
                        val request = camera.createCaptureRequest(CameraDevice.TEMPLATE_STILL_CAPTURE).apply { addTarget(reader.surface) }
                        request.set(CaptureRequest.CONTROL_MODE, CaptureRequest.CONTROL_MODE_AUTO)
                        session.capture(request.build(), null, handler)
                    }

                    override fun onConfigureFailed(session: CameraCaptureSession) {
                        result.complete(null)
                    }
                },
                handler,
            )
        } catch (e: RuntimeException) {
            Log.e(TAG, "The camera session could not start", e)
            result.complete(null)
        }
    }
}
