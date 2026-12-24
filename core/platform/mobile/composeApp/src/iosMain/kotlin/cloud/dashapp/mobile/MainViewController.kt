@file:OptIn(ExperimentalForeignApi::class, BetaInteropApi::class)

package cloud.dashapp.mobile

import androidx.compose.ui.window.ComposeUIViewController
import io.ktor.client.engine.HttpClientEngine
import io.ktor.client.engine.darwin.Darwin
import kotlin.coroutines.resume
import kotlinx.cinterop.BetaInteropApi
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.addressOf
import kotlinx.cinterop.alloc
import kotlinx.cinterop.memScoped
import kotlinx.cinterop.ptr
import kotlinx.cinterop.useContents
import kotlinx.cinterop.usePinned
import kotlinx.cinterop.value
import kotlinx.coroutines.CancellableContinuation
import kotlinx.coroutines.suspendCancellableCoroutine
import platform.CoreFoundation.CFDictionaryAddValue
import platform.CoreFoundation.CFDictionaryCreateMutable
import platform.CoreFoundation.CFMutableDictionaryRef
import platform.CoreFoundation.CFRelease
import platform.CoreFoundation.CFTypeRefVar
import platform.CoreFoundation.kCFBooleanTrue
import platform.CoreLocation.CLLocation
import platform.CoreLocation.CLLocationManager
import platform.CoreLocation.CLLocationManagerDelegateProtocol
import platform.CoreLocation.kCLAuthorizationStatusAuthorizedAlways
import platform.CoreLocation.kCLAuthorizationStatusAuthorizedWhenInUse
import platform.CoreLocation.kCLAuthorizationStatusNotDetermined
import platform.Foundation.CFBridgingRelease
import platform.Foundation.CFBridgingRetain
import platform.Foundation.NSBundle
import platform.Foundation.NSData
import platform.Foundation.NSError
import platform.Foundation.NSLocale
import platform.Foundation.NSString
import platform.Foundation.NSTemporaryDirectory
import platform.Foundation.NSURL
import platform.Foundation.NSUTF8StringEncoding
import platform.Foundation.create
import platform.Foundation.dataUsingEncoding
import platform.Foundation.preferredLanguages
import platform.Foundation.writeToFile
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
import platform.UIKit.UIActivityViewController
import platform.UIKit.UIApplication
import platform.UIKit.UIViewController
import platform.UIKit.popoverPresentationController
import platform.darwin.NSObject

private val platform by lazy { IosPlatform() }

/** iOS entry point, called from `ContentView.swift`. */
@Suppress("FunctionName", "ktlint:standard:function-naming")
fun MainViewController(): UIViewController = ComposeUIViewController { App(platform) }

/** A value of the app's Info.plist, filled from the build settings (`iosApp/Configuration/Config.xcconfig`). */
private fun info(key: String): String = (NSBundle.mainBundle.objectForInfoDictionaryKey(key) as? String).orEmpty().trim()

class IosPlatform : Platform {
    override val brand =
        Brand(
            Kind.of(info("AppKind")),
            info("CFBundleDisplayName"),
            info("AppOrg"),
            info("AppCode"),
            info("AppColor").let { if (it.isEmpty()) it else "#$it" },
            info("CFBundleShortVersionString"),
        )
    override val system = "ios"
    override val language: String get() = (NSLocale.preferredLanguages.firstOrNull() as? String).orEmpty()
    override val store: SecureStore = KeychainStore()
    override val engine: HttpClientEngine = Darwin.create()
    private val finder = PlaceFinder()

    override fun openUrl(url: String) {
        val u = NSURL.URLWithString(url) ?: return
        UIApplication.sharedApplication.openURL(u, emptyMap<Any?, Any>(), null)
    }

    override fun openFile(
        name: String,
        bytes: ByteArray,
    ) {
        val path = NSTemporaryDirectory() + name.substringAfterLast('/').ifEmpty { "file" }
        val data = if (bytes.isEmpty()) NSData() else bytes.usePinned { NSData.create(bytes = it.addressOf(0), length = bytes.size.toULong()) }
        data.writeToFile(path, atomically = true)
        val sheet = UIActivityViewController(activityItems = listOf(NSURL.fileURLWithPath(path)), applicationActivities = null)
        val top = UIApplication.sharedApplication.keyWindow?.rootViewController ?: return
        // On an iPad the sheet is a bubble that points somewhere.
        sheet.popoverPresentationController?.sourceView = top.view
        top.presentViewController(sheet, animated = true, completion = null)
    }

    override suspend fun locate(): Place? = finder.find()
}

/** One look at where the phone is; the first one asks the person. */
private class PlaceFinder :
    NSObject(),
    CLLocationManagerDelegateProtocol {
    private val manager = CLLocationManager()
    private var waiting: CancellableContinuation<Place?>? = null

    init {
        manager.delegate = this
    }

    suspend fun find(): Place? =
        suspendCancellableCoroutine { w ->
            waiting = w
            when (manager.authorizationStatus) {
                kCLAuthorizationStatusNotDetermined -> manager.requestWhenInUseAuthorization()
                kCLAuthorizationStatusAuthorizedAlways, kCLAuthorizationStatusAuthorizedWhenInUse -> manager.requestLocation()
                else -> found(null)
            }
        }

    private fun found(place: Place?) {
        waiting?.takeIf { it.isActive }?.resume(place)
        waiting = null
    }

    override fun locationManagerDidChangeAuthorization(manager: CLLocationManager) {
        if (waiting == null || manager.authorizationStatus == kCLAuthorizationStatusNotDetermined) return
        if (manager.authorizationStatus in listOf(kCLAuthorizationStatusAuthorizedAlways, kCLAuthorizationStatusAuthorizedWhenInUse)) {
            manager.requestLocation()
        } else {
            found(null)
        }
    }

    override fun locationManager(
        manager: CLLocationManager,
        didUpdateLocations: List<*>,
    ) {
        val last = didUpdateLocations.lastOrNull() as? CLLocation
        found(last?.let { l -> l.coordinate.useContents { Place(latitude, longitude, l.horizontalAccuracy) } })
    }

    override fun locationManager(
        manager: CLLocationManager,
        didFailWithError: NSError,
    ) = found(null)
}

/** Generic-password items of the iOS Keychain, readable after the first unlock, never synced to other devices. */
class KeychainStore(
    private val service: String = NSBundle.mainBundle.bundleIdentifier ?: "cloud.dashapp.mobile",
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
