package cloud.dashapp.tracker

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.media.AudioAttributes
import android.media.RingtoneManager
import android.os.Build
import android.os.IBinder
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat

/**
 * The foreground service that keeps a session recording while the app is not on screen, with an ongoing notification
 * for as long as it runs. It is also the service the screen-capture projection belongs to (Android 14 requires one of
 * type `mediaProjection` before the consent may become a projection).
 *
 * START_NOT_STICKY: a tracker the system killed must not quietly come back and record.
 */
class KeepAliveService : Service() {
    private var text = ""

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(
        intent: Intent?,
        flags: Int,
        startId: Int,
    ): Int {
        intent?.getStringExtra(EXTRA_TEXT)?.let { text = it }
        val projecting = intent?.action == ACTION_PROJECT
        if (!promote(projecting)) {
            stopSelf()
            return START_NOT_STICKY
        }
        if (projecting) {
            val data = intent?.let { ContextCompatIntent.data(it) }
            val code = intent?.getIntExtra(EXTRA_CODE, 0) ?: 0
            if (data != null) ScreenCapture.start(this, code, data)
        }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        ScreenCapture.release()
        super.onDestroy()
    }

    /** Enters the foreground with the types this session needs; a refusal is logged and survived, not crashed on. */
    private fun promote(projecting: Boolean): Boolean =
        try {
            var types = 0
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) types = types or ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && (projecting || ScreenCapture.live)) {
                types = types or ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION
            }
            // Android 11+ lets a service use the camera off screen only with this type, and only with the CAMERA grant.
            val camera = ContextCompat.checkSelfPermission(this, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && camera) types = types or ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA
            // Places while the app is not on screen: only with this type, and only once the person allowed them.
            val place = PLACE.any { ContextCompat.checkSelfPermission(this, it) == PackageManager.PERMISSION_GRANTED }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && place) types = types or ServiceInfo.FOREGROUND_SERVICE_TYPE_LOCATION
            ServiceCompat.startForeground(this, ONGOING_ID, ongoing(this, text.ifEmpty { "Tracking time" }), types)
            true
        } catch (e: RuntimeException) {
            Log.e(TAG, "The tracking service could not run in the foreground", e)
            false
        }

    /** `Intent.getParcelableExtra` by Android version. */
    private object ContextCompatIntent {
        @Suppress("DEPRECATION")
        fun data(intent: Intent): Intent? =
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                intent.getParcelableExtra(EXTRA_DATA, Intent::class.java)
            } else {
                intent.getParcelableExtra(EXTRA_DATA)
            }
    }

    companion object {
        private const val TAG = "TimeTracker"
        private const val ACTION_PROJECT = "cloud.dashapp.tracker.PROJECT"
        private const val EXTRA_TEXT = "text"
        private const val EXTRA_CODE = "code"
        private const val EXTRA_DATA = "data"
        private val PLACE = listOf(Manifest.permission.ACCESS_FINE_LOCATION, Manifest.permission.ACCESS_COARSE_LOCATION)
        private const val ONGOING_ID = 7
        private const val CAPTURE_ID = 8
        private const val REMIND_ID = 9
        private const val CHANNEL = "tracking"
        private const val CAPTURE_LOUD = "captures"
        private const val CAPTURE_QUIET = "captures-quiet"

        fun start(
            context: Context,
            text: String,
        ) {
            channels(context)
            ContextCompat.startForegroundService(context, Intent(context, KeepAliveService::class.java).putExtra(EXTRA_TEXT, text))
        }

        /** Hands the accepted screen-capture consent to the service, which turns it into a projection. */
        fun project(
            context: Context,
            code: Int,
            data: Intent,
        ) {
            channels(context)
            val intent =
                Intent(context, KeepAliveService::class.java).setAction(ACTION_PROJECT).putExtra(EXTRA_CODE, code).putExtra(EXTRA_DATA, data)
            ContextCompat.startForegroundService(context, intent)
        }

        fun stop(context: Context) {
            ScreenCapture.release()
            context.stopService(Intent(context, KeepAliveService::class.java))
        }

        /** Every capture is announced the moment it happens, with the shutter sound unless muted; the notice shows either way. */
        fun announce(
            context: Context,
            sound: Boolean,
        ) {
            val channel = if (sound) CAPTURE_LOUD else CAPTURE_QUIET
            val icon = android.R.drawable.ic_menu_camera
            say(context, CAPTURE_ID, channel, icon, "Screenshot taken", "Time Tracker took a screenshot for your organization.")
        }

        /** What the person should know now, like a pause that is about to come. */
        fun remind(
            context: Context,
            text: String,
        ) = say(context, REMIND_ID, CAPTURE_QUIET, android.R.drawable.ic_menu_recent_history, "Time Tracker", text)

        @Suppress("LongParameterList")
        private fun say(
            context: Context,
            id: Int,
            channel: String,
            icon: Int,
            title: String,
            text: String,
        ) {
            channels(context)
            val n =
                NotificationCompat
                    .Builder(context, channel)
                    .setSmallIcon(icon)
                    .setContentTitle(title)
                    .setContentText(text)
                    .setContentIntent(openApp(context))
                    .setAutoCancel(true)
                    .build()
            context.getSystemService(NotificationManager::class.java).notify(id, n)
        }

        private fun ongoing(
            context: Context,
            text: String,
        ): Notification =
            NotificationCompat
                .Builder(context, CHANNEL)
                .setSmallIcon(android.R.drawable.ic_menu_recent_history)
                .setContentTitle("Time Tracker is recording")
                .setContentText(text)
                .setOngoing(true)
                .setContentIntent(openApp(context))
                .build()

        private fun openApp(context: Context): PendingIntent =
            PendingIntent.getActivity(
                context,
                0,
                Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
                PendingIntent.FLAG_IMMUTABLE,
            )

        private fun channels(context: Context) {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
            val nm = context.getSystemService(NotificationManager::class.java)
            nm.createNotificationChannel(NotificationChannel(CHANNEL, "Tracking", NotificationManager.IMPORTANCE_LOW))
            val loud = NotificationChannel(CAPTURE_LOUD, "Screenshots", NotificationManager.IMPORTANCE_HIGH)
            loud.setSound(
                RingtoneManager.getDefaultUri(RingtoneManager.TYPE_NOTIFICATION),
                AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_NOTIFICATION).build(),
            )
            nm.createNotificationChannel(loud)
            val quiet = NotificationChannel(CAPTURE_QUIET, "Screenshots without sound, and reminders", NotificationManager.IMPORTANCE_DEFAULT)
            quiet.setSound(null, null)
            nm.createNotificationChannel(quiet)
        }
    }
}
