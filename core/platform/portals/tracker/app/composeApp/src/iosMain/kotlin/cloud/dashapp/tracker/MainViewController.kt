@file:OptIn(ExperimentalForeignApi::class, BetaInteropApi::class)

package cloud.dashapp.tracker

import androidx.compose.ui.window.ComposeUIViewController
import io.ktor.client.engine.HttpClientEngine
import io.ktor.client.engine.darwin.Darwin
import kotlinx.cinterop.BetaInteropApi
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.addressOf
import kotlinx.cinterop.alloc
import kotlinx.cinterop.memScoped
import kotlinx.cinterop.ptr
import kotlinx.cinterop.usePinned
import kotlinx.cinterop.value
import platform.CoreFoundation.CFDictionaryAddValue
import platform.CoreFoundation.CFDictionaryCreateMutable
import platform.CoreFoundation.CFMutableDictionaryRef
import platform.CoreFoundation.CFRelease
import platform.CoreFoundation.CFTypeRefVar
import platform.CoreFoundation.kCFBooleanTrue
import platform.Foundation.CFBridgingRelease
import platform.Foundation.CFBridgingRetain
import platform.Foundation.NSBundle
import platform.Foundation.NSData
import platform.Foundation.NSDate
import platform.Foundation.NSLocale
import platform.Foundation.NSString
import platform.Foundation.NSTimeZone
import platform.Foundation.NSURL
import platform.Foundation.NSUTF8StringEncoding
import platform.Foundation.create
import platform.Foundation.currentLocale
import platform.Foundation.dataUsingEncoding
import platform.Foundation.localTimeZone
import platform.Foundation.localeIdentifier
import platform.Foundation.timeIntervalSince1970
import platform.Security.SecItemAdd
import platform.Security.SecItemCopyMatching
import platform.Security.SecItemDelete
import platform.Security.SecRandomCopyBytes
import platform.Security.errSecSuccess
import platform.Security.kSecAttrAccessible
import platform.Security.kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
import platform.Security.kSecAttrAccount
import platform.Security.kSecAttrService
import platform.Security.kSecClass
import platform.Security.kSecClassGenericPassword
import platform.Security.kSecMatchLimit
import platform.Security.kSecMatchLimitOne
import platform.Security.kSecRandomDefault
import platform.Security.kSecReturnData
import platform.Security.kSecValueData
import platform.UIKit.UIApplication
import platform.UIKit.UIApplicationState
import platform.UIKit.UIDevice
import platform.UIKit.UIViewController

private val platform by lazy { IosPlatform() }

/** iOS entry point, called from `ContentView.swift`. */
@Suppress("FunctionName", "ktlint:standard:function-naming")
fun MainViewController(): UIViewController = ComposeUIViewController { App(platform) }

/**
 * iOS lets no app see the screen, other apps or the camera in the background, and an app that is not in front does not
 * run: the tracker counts time while it is open, and leaving it counts as idle. No screenshots, no camera picture.
 */
class IosPlatform : Platform {
    override val store: SecureStore = KeychainStore()
    override val engine: HttpClientEngine = Darwin.create()
    override val capabilities = Capabilities(background = false, screenshots = false, webcam = false)
    override val facts =
        PhoneFacts(
            name = UIDevice.currentDevice.name.take(MAX_FACT),
            platform = "ios",
            appVersion = (NSBundle.mainBundle.objectForInfoDictionaryKey("CFBundleShortVersionString") as? String).orEmpty().ifEmpty { "1.0.0" },
            osName = UIDevice.currentDevice.systemName,
            osVersion = UIDevice.currentDevice.systemVersion,
            locale = NSLocale.currentLocale.localeIdentifier.replace('_', '-'),
            timeZone = NSTimeZone.localTimeZone.name,
        )

    override fun now(): Long = (NSDate().timeIntervalSince1970 * MS).toLong()

    override fun randomBytes(count: Int): ByteArray {
        val bytes = ByteArray(count)
        bytes.usePinned { SecRandomCopyBytes(kSecRandomDefault, count.toULong(), it.addressOf(0)) }
        return bytes
    }

    override fun openUrl(url: String) {
        val u = NSURL.URLWithString(url) ?: return
        UIApplication.sharedApplication.openURL(u, emptyMap<Any?, Any>(), null)
    }

    override fun inUse(): Boolean = UIApplication.sharedApplication.applicationState == UIApplicationState.UIApplicationStateActive

    override fun keepAlive(
        on: Boolean,
        text: String,
    ) = Unit

    override suspend fun allowScreenCapture(): Boolean = false

    override suspend fun capture(spec: ShotSpec): Shot? = null

    override fun announceCapture(sound: Boolean) = Unit

    private companion object {
        const val MAX_FACT = 200
        const val MS = 1000.0
    }
}

/** Generic-password items of the iOS Keychain, readable after the first unlock, never synced to other devices. */
class KeychainStore(
    private val service: String = NSBundle.mainBundle.bundleIdentifier ?: "cloud.dashapp.tracker",
) : SecureStore {
    private fun query(key: String): CFMutableDictionaryRef? {
        val q = CFDictionaryCreateMutable(null, 0, null, null)
        CFDictionaryAddValue(q, kSecClass, kSecClassGenericPassword)
        CFDictionaryAddValue(q, kSecAttrService, CFBridgingRetain(service as NSString))
        CFDictionaryAddValue(q, kSecAttrAccount, CFBridgingRetain(key as NSString))
        return q
    }

    override fun get(key: String): String? =
        memScoped {
            val q = query(key)
            CFDictionaryAddValue(q, kSecReturnData, kCFBooleanTrue)
            CFDictionaryAddValue(q, kSecMatchLimit, kSecMatchLimitOne)
            val result = alloc<CFTypeRefVar>()
            val status = SecItemCopyMatching(q, result.ptr)
            CFRelease(q)
            if (status != errSecSuccess) return@memScoped null
            val data = CFBridgingRelease(result.value) as? NSData ?: return@memScoped null
            NSString.create(data = data, encoding = NSUTF8StringEncoding)?.toString()
        }

    override fun set(
        key: String,
        value: String?,
    ) {
        val del = query(key)
        SecItemDelete(del)
        CFRelease(del)
        if (value == null) return
        val data = (value as NSString).dataUsingEncoding(NSUTF8StringEncoding) ?: return
        val add = query(key)
        CFDictionaryAddValue(add, kSecValueData, CFBridgingRetain(data))
        CFDictionaryAddValue(add, kSecAttrAccessible, kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly)
        SecItemAdd(add, null)
        CFRelease(add)
    }
}
