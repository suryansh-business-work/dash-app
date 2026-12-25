package cloud.dashapp.mobile

import android.Manifest
import android.annotation.SuppressLint
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Matrix
import android.location.LocationManager
import android.media.ExifInterface
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.CancellationSignal
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import android.webkit.MimeTypeMap
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import androidx.core.location.LocationManagerCompat
import androidx.core.splashscreen.SplashScreen.Companion.installSplashScreen
import io.ktor.client.engine.HttpClientEngine
import io.ktor.client.engine.okhttp.OkHttp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream
import java.io.File
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.util.Locale
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import kotlin.coroutines.resume

/** Android entry point; [BuildConfig] says which app this is. The back button walks the app's stack. */
class MainActivity : ComponentActivity() {
    private var model: AppModel? = null
    private var answer: ((Boolean) -> Unit)? = null
    private val asking =
        registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { given ->
            answer?.invoke(given.values.any { it })
            answer = null
        }

    private var taken: ((Boolean) -> Unit)? = null
    private val taking =
        registerForActivityResult(ActivityResultContracts.TakePicture()) { ok ->
            taken?.invoke(ok)
            taken = null
        }

    override fun onCreate(savedInstanceState: Bundle?) {
        installSplashScreen()
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        val platform = AndroidPlatform(this, ::ask, ::take)
        val model = AppModel(platform)
        this.model = model
        // Turned around, or opened again from the list of recent apps, it has the link of long ago.
        val old = savedInstanceState != null || (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0
        if (!old) opened(intent)
        onBackPressedDispatcher.addCallback(
            this,
            object : OnBackPressedCallback(true) {
                override fun handleOnBackPressed() {
                    if (!model.back()) {
                        isEnabled = false
                        onBackPressedDispatcher.onBackPressed()
                        isEnabled = true
                    }
                }
            },
        )
        setContent { App(platform, model) }
    }

    /** A link while the app is open already. */
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        opened(intent)
    }

    private fun opened(intent: Intent) {
        if (intent.action == Intent.ACTION_VIEW) intent.dataString?.let { model?.linkOpened(it) }
    }

    /** Opens the camera, which writes the picture to [into]; false when none was taken. */
    private suspend fun take(into: Uri): Boolean =
        suspendCancellableCoroutine { waiting ->
            taken = { if (waiting.isActive) waiting.resume(it) }
            try {
                taking.launch(into)
            } catch (_: ActivityNotFoundException) {
                taken?.invoke(false)
            }
        }

    /** Asks the person for the first of these permissions; true when one of them was given. */
    private suspend fun ask(permissions: List<String>): Boolean =
        suspendCancellableCoroutine { waiting ->
            answer = { if (waiting.isActive) waiting.resume(it) }
            asking.launch(permissions.toTypedArray())
        }
}

class AndroidPlatform(
    private val context: Context,
    private val ask: suspend (List<String>) -> Boolean,
    private val take: suspend (Uri) -> Boolean,
) : Platform {
    override val brand =
        Brand(
            Kind.of(BuildConfig.APP_KIND),
            context.applicationInfo.loadLabel(context.packageManager).toString(),
            BuildConfig.APP_ORG,
            BuildConfig.APP_CODE,
            BuildConfig.APP_COLOR,
            BuildConfig.VERSION_NAME,
            BuildConfig.APP_SCHEME,
            BuildConfig.APP_LINK_HOST,
        )
    override val system = "android"
    override val language: String get() = Locale.getDefault().toLanguageTag()
    override val store: SecureStore = KeystoreStore(context)
    override val engine: HttpClientEngine = OkHttp.create()
    override val model = "${Build.MANUFACTURER} ${Build.MODEL}"
    override val os = "Android ${Build.VERSION.RELEASE}"
    override val crashes: SecureStore = FileStore(context.filesDir.resolve("broken"))
    override val screens: SecureStore = FileStore(context.filesDir.resolve("seen"))
    private var refused = false
    private var words: () -> Words = { Words.English }

    override fun speaks(words: () -> Words) {
        this.words = words
    }

    override fun onCrash(told: (Throwable) -> Unit) = LastWords.listen(told)

    override fun share(
        text: String,
        url: String,
    ) {
        val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, "$text\n$url")
        show(Intent.createChooser(send, null))
    }

    override fun openUrl(url: String) = show(Intent(Intent.ACTION_VIEW, Uri.parse(url)))

    override fun openFile(
        name: String,
        bytes: ByteArray,
    ) {
        val file = shared(File(name).name.ifEmpty { "file" })
        file.writeBytes(bytes)
        val uri = uriOf(file)
        val type = typeOf(file.extension.lowercase())
        val view = Intent(Intent.ACTION_VIEW).setDataAndType(uri, type).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        show(view, shareSheet(uri, type, file.name))
    }

    /** The phone's share sheet, for a file that no app shows: to keep it, or send it on. */
    private fun shareSheet(
        uri: Uri,
        type: String,
        name: String,
    ): Intent {
        val send = Intent(Intent.ACTION_SEND).setType(type).putExtra(Intent.EXTRA_STREAM, uri)
        // The permission to read goes along with the clip.
        send.clipData = ClipData.newRawUri(name, uri)
        send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        return Intent.createChooser(send, name).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }

    /** A file other apps may open while this app says so. */
    private fun shared(name: String) = File(context.cacheDir, "opened").apply { mkdirs() }.resolve(name)

    private fun uriOf(file: File): Uri = FileProvider.getUriForFile(context, "${context.packageName}.files", file)

    override suspend fun photo(): ByteArray? {
        val file = shared("photo.jpg")
        if (!take(uriOf(file))) return null
        return withContext(Dispatchers.IO) { smaller(file).also { file.delete() } }
    }

    /** The picture upright, at most [SIDE] pixels on its longer side. */
    private fun smaller(file: File): ByteArray? {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(file.path, bounds)
        val longer = maxOf(bounds.outWidth, bounds.outHeight)
        val whole = BitmapFactory.decodeFile(file.path, BitmapFactory.Options().apply { inSampleSize = maxOf(1, longer / SIDE) }) ?: return null
        val turn =
            when (ExifInterface(file.path).getAttributeInt(ExifInterface.TAG_ORIENTATION, 0)) {
                ExifInterface.ORIENTATION_ROTATE_90 -> 90f
                ExifInterface.ORIENTATION_ROTATE_180 -> 180f
                ExifInterface.ORIENTATION_ROTATE_270 -> 270f
                else -> 0f
            }
        val scale = minOf(1f, SIDE.toFloat() / maxOf(whole.width, whole.height))
        val change =
            Matrix().apply {
                postScale(scale, scale)
                postRotate(turn)
            }
        val out = ByteArrayOutputStream()
        Bitmap.createBitmap(whole, 0, 0, whole.width, whole.height, change, true).compress(Bitmap.CompressFormat.JPEG, QUALITY, out)
        return out.toByteArray()
    }

    private companion object {
        const val SIDE = 1600
        const val QUALITY = 80
    }

    /** Opens the first of [intents] that an app on this phone takes. */
    private fun show(vararg intents: Intent) {
        val taken =
            intents.any {
                try {
                    context.startActivity(it.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                    true
                } catch (_: ActivityNotFoundException) {
                    false
                }
            }
        if (!taken) Toast.makeText(context, words()(Word.NoAppForIt), Toast.LENGTH_LONG).show()
    }

    private fun may(permission: String) = ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED

    @SuppressLint("MissingPermission") // checked just before
    override suspend fun locate(): Place? {
        val wanted = listOf(Manifest.permission.ACCESS_FINE_LOCATION, Manifest.permission.ACCESS_COARSE_LOCATION)
        if (wanted.none(::may)) {
            // Asked once while the app is open, not every half minute.
            if (refused || !ask(wanted)) {
                refused = true
                return null
            }
        }
        val manager = context.getSystemService(Context.LOCATION_SERVICE) as LocationManager
        val provider = listOf(LocationManager.GPS_PROVIDER, LocationManager.NETWORK_PROVIDER).firstOrNull { it in manager.getProviders(true) } ?: return null
        return suspendCancellableCoroutine { waiting ->
            LocationManagerCompat.getCurrentLocation(manager, provider, null as CancellationSignal?, ContextCompat.getMainExecutor(context)) { l ->
                if (waiting.isActive) waiting.resume(l?.let { Place(it.latitude, it.longitude, it.accuracy.toDouble()) })
            }
        }
    }
}

/** The type of a file by its [extension]. Many phones do not know Markdown; every app that takes text can take it. */
private fun typeOf(extension: String): String {
    val known = if (extension == "md") "text/plain" else MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension)
    return known ?: "application/octet-stream"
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
        const val NAME = "dashapp"
        const val KEYSTORE = "AndroidKeyStore"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val TAG_BITS = 128
        const val IV_BYTES = 12
    }
}
