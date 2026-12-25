package cloud.dashapp.tracker

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.serialization.Serializable
import kotlin.math.PI
import kotlin.math.asin
import kotlin.math.cos
import kotlin.math.pow
import kotlin.math.sin
import kotlin.math.sqrt

/** A place, as the device API takes it. */
@Serializable
data class Place(
    val latitude: Double,
    val longitude: Double,
    val accuracy: Double = 0.0,
)

/** Metres between two places on the ground. */
@Suppress("MagicNumber") // degrees to radians, and the earth's diameter
fun metres(
    a: Place,
    b: Place,
): Double {
    val rad = PI / 180
    val lat = sin((b.latitude - a.latitude) * rad / 2).pow(2)
    val lng = sin((b.longitude - a.longitude) * rad / 2).pow(2)
    return 12_742_000 * asin(sqrt(lat + cos(a.latitude * rad) * cos(b.latitude * rad) * lng))
}

/** The page of a map with a pin on the place. It opens in the browser, only when the person asks for it. */
fun mapUrl(
    latitude: Double,
    longitude: Double,
) = "https://www.openstreetmap.org/?mlat=$latitude&mlon=$longitude#map=16/$latitude/$longitude"

/**
 * Where the person is while they record: only when the organization asks for places (device API section 12), only while
 * recording, and only once the person let the phone say it. What could not be sent waits in memory, never on the phone's disk.
 */
class Places(
    private val api: DeviceApi,
    private val platform: Platform,
    private val newId: () -> String,
) {
    private val todayFlow = MutableStateFlow<List<PlaceRow>>(emptyList())

    /** What is stored about the person's places today. */
    val today: StateFlow<List<PlaceRow>> = todayFlow.asStateFlow()

    private var last: Place? = null
    private var lastAt = 0L
    private val waiting = mutableListOf<PlaceItem>()

    /** Recording started: its first place is asked at once. */
    fun begin() {
        last = null
        lastAt = 0
    }

    /** One look at the clock while recording: asks the phone for its place when it is time and sends it when the person moved. */
    suspend fun step(
        now: Long,
        rules: LocationSettings,
    ) {
        if (!rules.enabled || (lastAt > 0 && now - lastAt < rules.everyMinutes.coerceAtLeast(1) * Recorder.MINUTE)) return
        lastAt = now
        val here = platform.place() ?: return
        val from = last
        if (from != null && metres(from, here) < rules.minMeters) return
        last = here
        waiting += PlaceItem(newId(), now, here.latitude, here.longitude, here.accuracy)
        send(now)
    }

    private suspend fun send(now: Long) {
        val items = waiting.take(MOST)
        when (val r = api.places(PlacesBody(now, items))) {
            is Res.Ok -> waiting.removeAll(items)
            // Switched off meanwhile, or not taken: nothing of it stays here.
            is Res.Fail -> if (!r.retry) waiting.clear()
        }
    }

    suspend fun load() {
        api.myPlaces().orNull()?.let { todayFlow.value = it.places }
    }

    fun forget() {
        waiting.clear()
        todayFlow.value = emptyList()
        begin()
    }

    private companion object {
        const val MOST = 100
    }
}
