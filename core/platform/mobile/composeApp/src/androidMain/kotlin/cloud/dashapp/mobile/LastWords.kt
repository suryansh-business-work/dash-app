package cloud.dashapp.mobile

import java.io.File
import java.io.IOException

/**
 * Hears what ends the app, on any thread, and lets Android go on as it always does. Installed once; every new activity
 * brings its own listener.
 */
internal object LastWords : Thread.UncaughtExceptionHandler {
    private var before: Thread.UncaughtExceptionHandler? = null
    private var installed = false

    @Volatile
    private var told: (Throwable) -> Unit = {}

    @Synchronized
    fun listen(told: (Throwable) -> Unit) {
        this.told = told
        if (installed) return
        installed = true
        before = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler(this)
    }

    override fun uncaughtException(
        thread: Thread,
        e: Throwable,
    ) {
        try {
            told(e)
        } finally {
            before?.uncaughtException(thread, e)
        }
    }
}

/**
 * One file of the app per key, written before [set] returns: an app that is ending has no time for more. No other app can
 * read them and no backup takes them, but they have no key of their own as [KeystoreStore] has: never for a sign-in.
 */
internal class FileStore(
    private val folder: File,
) : SecureStore {
    override fun get(key: String): String? =
        try {
            folder.resolve(key).takeIf { it.isFile }?.readText()
        } catch (_: IOException) {
            null
        }

    override fun set(
        key: String,
        value: String?,
    ) {
        val file = folder.resolve(key)
        if (value == null) {
            file.delete()
            return
        }
        folder.mkdirs()
        file.writeText(value)
    }
}
