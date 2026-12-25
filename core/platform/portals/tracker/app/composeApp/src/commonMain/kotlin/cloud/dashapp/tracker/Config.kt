package cloud.dashapp.tracker

/** Where the app talks to: the Time Tracker portal's device API (`../../DEVICE_API.md`). */
object Config {
    const val BASE_URL = "https://tracker.dashapp.cloud"

    /** The version of the device API this app speaks (`x-device-api`). */
    const val API_VERSION = "1"
}

/** Small values kept by the platform: Android Keystore-encrypted preferences, the iOS Keychain. */
interface SecureStore {
    operator fun get(key: String): String?

    operator fun set(
        key: String,
        value: String?,
    )

    companion object {
        /** The device token (`dtk_…`), sent as `Authorization: Bearer`. */
        const val TOKEN = "token"

        /** A random id made at the first start and kept (`machineId`); never a hardware serial. */
        const val MACHINE = "machine"

        /** The organization's own login link, sent again at the next sign-in. */
        const val LOGIN = "login"

        /** Sessions and intervals still to send (JSON), so nothing recorded offline is lost. */
        const val OUTBOX = "outbox"
        const val THEME = "theme"
        const val LOOK = "look"

        /** "off" when the person muted the capture sound on this phone. */
        const val SOUND = "sound"

        /** "bar" when the person wants the day's progress as a bar. */
        const val PROGRESS = "progress"
    }
}

/** A store in memory, for tests and previews. */
class MemoryStore(
    initial: Map<String, String> = emptyMap(),
) : SecureStore {
    private val values = initial.toMutableMap()

    override fun get(key: String): String? = values[key]

    override fun set(
        key: String,
        value: String?,
    ) {
        if (value == null) values.remove(key) else values[key] = value
    }
}
