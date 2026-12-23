@file:OptIn(ExperimentalForeignApi::class, BetaInteropApi::class)

package cloud.dashapp.laundry

import androidx.compose.ui.window.ComposeUIViewController
import io.ktor.client.engine.HttpClientEngine
import io.ktor.client.engine.darwin.Darwin
import kotlinx.cinterop.BetaInteropApi
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.alloc
import kotlinx.cinterop.memScoped
import kotlinx.cinterop.ptr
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
import platform.Foundation.NSString
import platform.Foundation.NSURL
import platform.Foundation.NSUTF8StringEncoding
import platform.Foundation.create
import platform.Foundation.dataUsingEncoding
import platform.Security.SecItemAdd
import platform.Security.SecItemCopyMatching
import platform.Security.SecItemDelete
import platform.Security.errSecSuccess
import platform.Security.kSecAttrAccessible
import platform.Security.kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
import platform.Security.kSecAttrAccount
import platform.Security.kSecAttrService
import platform.Security.kSecClass
import platform.Security.kSecClassGenericPassword
import platform.Security.kSecMatchLimit
import platform.Security.kSecMatchLimitOne
import platform.Security.kSecReturnData
import platform.Security.kSecValueData
import platform.UIKit.UIApplication
import platform.UIKit.UIViewController

private val platform by lazy { IosPlatform() }

/** iOS entry point, called from `ContentView.swift`. */
@Suppress("FunctionName", "ktlint:standard:function-naming")
fun MainViewController(): UIViewController = ComposeUIViewController { App(platform) }

/** A value of the app's Info.plist, filled from the build settings (`iosApp/Configuration/Config.xcconfig`). */
private fun info(key: String): String = (NSBundle.mainBundle.objectForInfoDictionaryKey(key) as? String).orEmpty().trim()

class IosPlatform : Platform {
    override val flavour: Flavour = Flavour.of(info("LaundryFlavour"))
    override val laundry: String = info("LaundryOrg")
    override val store: SecureStore = KeychainStore()
    override val engine: HttpClientEngine = Darwin.create()

    override fun openUrl(url: String) {
        val u = NSURL.URLWithString(url) ?: return
        UIApplication.sharedApplication.openURL(u, emptyMap<Any?, Any>(), null)
    }
}

/** Generic-password items of the iOS Keychain, readable after the first unlock, never synced to other devices. */
class KeychainStore(
    private val service: String = NSBundle.mainBundle.bundleIdentifier ?: "cloud.dashapp.laundry",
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
