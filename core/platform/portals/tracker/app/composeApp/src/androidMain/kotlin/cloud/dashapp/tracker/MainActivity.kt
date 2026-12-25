package cloud.dashapp.tracker

import android.Manifest
import android.app.KeyguardManager
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.location.LocationManager
import android.media.projection.MediaProjectionManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.CancellationSignal
import android.os.PowerManager
import android.provider.Settings
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import androidx.core.location.LocationManagerCompat
import androidx.core.splashscreen.SplashScreen.Companion.installSplashScreen
import io.ktor.client.engine.HttpClientEngine
import io.ktor.client.engine.okhttp.OkHttp
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withTimeoutOrNull
import java.io.File
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.security.SecureRandom
import java.util.Locale
import java.util.TimeZone
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import kotlin.coroutines.resume

/** Android entry point. It owns the system prompts: screen capture, the camera and notifications. */
class MainActivity : ComponentActivity() {
    private var captureAnswer: CompletableDeferred<Boolean>? = null
    private var permissionAnswer: CompletableDeferred<Boolean>? = null

    private val capturePrompt =
        registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
            val data = result.data
            val allowed = result.resultCode == RESULT_OK && data != null
            if (allowed) KeepAliveService.project(this, result.resultCode, data!!)
            captureAnswer?.complete(allowed)
        }

    private val permissionPrompt =
        registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { permissionAnswer?.complete(it.containsValue(true)) }

    private val notificationPrompt = registerForActivityResult(ActivityResultContracts.RequestPermission()) { }

    override fun onCreate(savedInstanceState: Bundle?) {
        installSplashScreen()
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && !granted(Manifest.permission.POST_NOTIFICATIONS)) {
            notificationPrompt.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
        TrackerProcess.activity = this
        val model = TrackerProcess.model(this)
        setContent { App(model.platform, model, loop = false) }
    }

    override fun onDestroy() {
        if (TrackerProcess.activity === this) TrackerProcess.activity = null
        super.onDestroy()
    }

    private fun granted(permission: String) = ContextCompat.checkSelfPermission(this, permission) == PackageManager.PERMISSION_GRANTED

    /** Android's own screen-capture prompt, asked at the start of every session the organization takes screenshots in. */
    suspend fun askCapture(): Boolean {
        val answer = CompletableDeferred<Boolean>().also { captureAnswer = it }
        capturePrompt.launch(getSystemService(MediaProjectionManager::class.java).createScreenCaptureIntent())
        return answer.await()
    }

    /** Any one of [wanted] is enough; a permission given before is not asked again. */
    suspend fun ask(wanted: List<String>): Boolean {
        if (wanted.any(::granted)) return true
        val answer = CompletableDeferred<Boolean>().also { permissionAnswer = it }
        permissionPrompt.launch(wanted.toTypedArray())
        return answer.await()
    }
}

/**
 * One model per process: it outlives the screen, so recording goes on with the app closed (the foreground service keeps
 * the process). The screen only draws it.
 */
object TrackerProcess {
    var activity: MainActivity? = null
    private var model: AppModel? = null
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)

    fun model(context: Context): AppModel =
        model ?: AppModel(AndroidPlatform(context.applicationContext)).also { m ->
            model = m
            scope.launch { m.run() }
        }
}

class AndroidPlatform(
    private val context: Context,
) : Platform {
    private val random = SecureRandom()
    private val power = context.getSystemService(PowerManager::class.java)
    private val keyguard = context.getSystemService(KeyguardManager::class.java)
    private var cameraAllowed = false

    override val store: SecureStore = KeystoreStore(context)
    override val engine: HttpClientEngine = OkHttp.create()
    override val capabilities = Capabilities(background = true, screenshots = true, webcam = true)
    override val facts =
        PhoneFacts(
            name = "${Build.MANUFACTURER} ${Build.MODEL}".trim().take(MAX_FACT),
            platform = "android",
            appVersion = BuildConfig.VERSION_NAME,
            osName = "Android",
            osVersion = Build.VERSION.RELEASE.orEmpty(),
            locale = Locale.getDefault().toLanguageTag(),
            timeZone = TimeZone.getDefault().id,
        )

    override fun now(): Long = System.currentTimeMillis()

    override fun randomBytes(count: Int): ByteArray = ByteArray(count).also(random::nextBytes)

    override fun openUrl(url: String) {
        context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }

    /** A phone that is off or locked is not being used, whatever a timer says. */
    override fun inUse(): Boolean = power.isInteractive && !keyguard.isKeyguardLocked

    override fun keepAlive(
        on: Boolean,
        text: String,
    ) {
        if (on) KeepAliveService.start(context, text) else KeepAliveService.stop(context)
    }

    override suspend fun allowScreenCapture(): Boolean {
        ScreenCapture.release()
        val activity = TrackerProcess.activity ?: return false
        val allowed = activity.askCapture()
        if (allowed) cameraAllowed = activity.ask(listOf(Manifest.permission.CAMERA))
        return allowed && ScreenCapture.awaitLive()
    }

    override suspend fun capture(spec: ShotSpec): Shot? {
        val screen = ScreenCapture.frame() ?: return null
        val still = if (spec.webcamCorner != null && cameraAllowed) FrontCamera.still(context) else null
        return Pictures.compose(screen, still, spec)
    }

    override fun announceCapture(sound: Boolean) = KeepAliveService.announce(context, sound)

    override fun remind(text: String) = KeepAliveService.remind(context, text)

    private fun may(permission: String) = ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED

    override suspend fun allowPlace(): Boolean = PLACE.any(::may) || TrackerProcess.activity?.ask(PLACE) ?: false

    override suspend fun place(): Place? {
        if (PLACE.none(::may)) return null
        val manager = context.getSystemService(LocationManager::class.java)
        val provider = listOf(LocationManager.GPS_PROVIDER, LocationManager.NETWORK_PROVIDER).firstOrNull { it in manager.getProviders(true) } ?: return null
        return withTimeoutOrNull(PLACE_WAIT_MS) {
            suspendCancellableCoroutine { waiting ->
                LocationManagerCompat.getCurrentLocation(manager, provider, null as CancellationSignal?, ContextCompat.getMainExecutor(context)) { l ->
                    if (waiting.isActive) waiting.resume(l?.let { Place(it.latitude, it.longitude, it.accuracy.toDouble()) })
                }
            }
        }
    }

    override fun permissions(): List<PhonePermission> =
        listOfNotNull(
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                PhonePermission(
                    "notifications",
                    "Notifications",
                    "To show that recording runs, and every screenshot.",
                    may(Manifest.permission.POST_NOTIFICATIONS),
                )
            } else {
                null
            },
            PhonePermission("location", "Location", "Only for attendance with a place, or when your organization notes places.", PLACE.any(::may)),
            PhonePermission("camera", "Camera", "Only when your organization adds a small camera picture to screenshots.", may(Manifest.permission.CAMERA)),
        )

    override suspend fun grant(id: String) {
        val wanted =
            when (id) {
                "location" -> PLACE
                "camera" -> listOf(Manifest.permission.CAMERA)
                else -> if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) listOf(Manifest.permission.POST_NOTIFICATIONS) else return
            }
        // Refused twice, Android asks no more: only its settings page can give it.
        if (TrackerProcess.activity?.ask(wanted) == false) openAppSettings()
    }

    override fun openAppSettings() {
        val page = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null))
        context.startActivity(page.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }

    override fun share(
        name: String,
        text: String,
    ) {
        val file = File(context.cacheDir, "shared").apply { mkdirs() }.resolve(File(name).name)
        file.writeText(text)
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", file)
        val send = Intent(Intent.ACTION_SEND).setType("text/csv").putExtra(Intent.EXTRA_STREAM, uri)
        // The permission to read goes along with the clip.
        send.clipData = ClipData.newRawUri(file.name, uri)
        send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        context.startActivity(Intent.createChooser(send, file.name).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION))
    }

    override fun timeZones(): List<String> = TimeZone.getAvailableIDs().filter { '/' in it }.sorted()

    override fun utcOffsetMs(at: Long): Long = TimeZone.getDefault().getOffset(at).toLong()

    private companion object {
        val PLACE = listOf(Manifest.permission.ACCESS_FINE_LOCATION, Manifest.permission.ACCESS_COARSE_LOCATION)
        const val PLACE_WAIT_MS = 10_000L
        const val MAX_FACT = 200
    }
}

/** Preferences encrypted with an AES-GCM key that never leaves the Android Keystore. */
class KeystoreStore(
    context: Context,
) : SecureStore {
    private val prefs = context.getSharedPreferences(NAME, Context.MODE_PRIVATE)

    private fun key(): SecretKey {
        val ks = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        (ks.getEntry(NAME, null) as? KeyStore.SecretKeyEntry)?.let { return it.secretKey }
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
        gen.init(
            KeyGenParameterSpec
                .Builder(NAME, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .build(),
        )
        return gen.generateKey()
    }

    override fun get(key: String): String? {
        val stored = prefs.getString(key, null) ?: return null
        return try {
            val bytes = Base64.decode(stored, Base64.NO_WRAP)
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(TAG_BITS, bytes, 0, IV_BYTES))
            cipher.doFinal(bytes, IV_BYTES, bytes.size - IV_BYTES).decodeToString()
        } catch (_: GeneralSecurityException) {
            null // the key was reset (backup restore, new device): sign in again
        } catch (_: IllegalArgumentException) {
            null
        }
    }

    override fun set(
        key: String,
        value: String?,
    ) {
        if (value == null) {
            prefs.edit().remove(key).apply()
            return
        }
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, key())
        val out = cipher.iv + cipher.doFinal(value.encodeToByteArray())
        prefs.edit().putString(key, Base64.encodeToString(out, Base64.NO_WRAP)).apply()
    }

    private companion object {
        const val NAME = "dashapp_tracker"
        const val KEYSTORE = "AndroidKeyStore"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val TAG_BITS = 128
        const val IV_BYTES = 12
    }
}
