@file:OptIn(ExperimentalForeignApi::class, ExperimentalNativeApi::class)

package cloud.dashapp.mobile

import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.alloc
import kotlinx.cinterop.memScoped
import kotlinx.cinterop.ptr
import kotlinx.cinterop.toKString
import platform.posix.uname
import platform.posix.utsname
import kotlin.experimental.ExperimentalNativeApi
import kotlin.native.setUnhandledExceptionHook
import kotlin.native.terminateWithUnhandledException

/** Hears what ends the app in Kotlin code, and lets it end as it always does. Installed once. */
internal object LastWords {
    private var before: ((Throwable) -> Unit)? = null
    private var installed = false
    private var told: (Throwable) -> Unit = {}

    fun listen(told: (Throwable) -> Unit) {
        this.told = told
        if (installed) return
        installed = true
        before = setUnhandledExceptionHook { e -> ended(e) }
    }

    private fun ended(e: Throwable) {
        told(e)
        before?.invoke(e)
        // With a hook of its own the app would go on, broken.
        terminateWithUnhandledException(e)
    }
}

/** Apple's name of the phone's model, such as `iPhone15,3`. */
internal fun phoneModel(): String =
    memScoped {
        val about = alloc<utsname>()
        if (uname(about.ptr) == 0) about.machine.toKString() else ""
    }
