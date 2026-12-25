package cloud.dashapp.tracker

import io.ktor.client.HttpClient
import io.ktor.client.engine.HttpClientEngine
import io.ktor.client.plugins.HttpTimeout
import io.ktor.client.request.HttpRequestBuilder
import io.ktor.client.request.header
import io.ktor.client.request.request
import io.ktor.client.request.setBody
import io.ktor.client.statement.bodyAsBytes
import io.ktor.client.statement.bodyAsText
import io.ktor.http.ContentType
import io.ktor.http.HttpHeaders
import io.ktor.http.HttpMethod
import io.ktor.http.content.ByteArrayContent
import io.ktor.http.content.TextContent
import io.ktor.http.encodeURLParameter
import kotlinx.coroutines.CancellationException
import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.serializer

/** The answer of one call: the value, or the server's problem (`{error, code, fields}`, device API section 16). */
sealed interface Res<out T> {
    data class Ok<T>(
        val value: T,
    ) : Res<T>

    data class Fail(
        /** The HTTP status; 0 when the server could not be reached. */
        val status: Int,
        val code: String,
        val message: String,
        val fields: Map<String, String> = emptyMap(),
    ) : Res<Nothing> {
        /** Worth trying again later: no network, 429 or 5xx. Everything else is final. */
        val retry: Boolean get() = status == 0 || status == TOO_MANY || status >= SERVER

        /** The token ended (signed out elsewhere, device removed, access ended). */
        val signedOut: Boolean get() = status == UNAUTHORIZED
    }

    companion object {
        const val UNAUTHORIZED = 401
        private const val TOO_MANY = 429
        private const val SERVER = 500
    }
}

/** The value, or null on a problem. */
fun <T> Res<T>.orNull(): T? = (this as? Res.Ok<T>)?.value

/**
 * The Time Tracker portal's device API (`core/platform/portals/tracker/DEVICE_API.md`), as a phone speaks it. Every call
 * sends `x-device-api`, `x-tracker-version` and `x-tracker-platform`; signed-in calls the device token. A 401 calls
 * [onSignedOut] with the server's sentence.
 */
@Suppress("TooManyFunctions") // one function per route of the device API
class DeviceApi(
    engine: HttpClientEngine,
    private val store: SecureStore,
    private val appVersion: String,
    private val platform: String,
    private val onSignedOut: (String) -> Unit = {},
    private val base: String = Config.BASE_URL,
) {
    private val http =
        HttpClient(engine) {
            expectSuccess = false
            install(HttpTimeout) {
                requestTimeoutMillis = TIMEOUT_MS
                socketTimeoutMillis = TIMEOUT_MS
            }
        }

    /** The headers every call carries. */
    private fun HttpRequestBuilder.says(
        accept: String,
        signedIn: Boolean,
    ) {
        header(HttpHeaders.Accept, accept)
        header("x-device-api", Config.API_VERSION)
        header("x-tracker-version", appVersion)
        header("x-tracker-platform", platform)
        if (signedIn) store[SecureStore.TOKEN]?.let { header(HttpHeaders.Authorization, "Bearer $it") }
    }

    /** One call. [body] is JSON text, or raw bytes for a screenshot piece. */
    @Suppress("TooGenericExceptionCaught")
    private suspend fun <T> call(
        method: HttpMethod,
        path: String,
        out: KSerializer<T>,
        body: Any? = null,
        signedIn: Boolean = true,
    ): Res<T> {
        val text: String
        val status: Int
        try {
            val res =
                http.request(base.trimEnd('/') + path) {
                    this.method = method
                    says("application/json", signedIn)
                    when (body) {
                        is ByteArray -> setBody(ByteArrayContent(body, ContentType.Application.OctetStream))
                        is String -> setBody(TextContent(body, ContentType.Application.Json))
                        else -> if (method == HttpMethod.Post) setBody(TextContent("{}", ContentType.Application.Json))
                    }
                }
            status = res.status.value
            text = res.bodyAsText()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            return Res.Fail(0, "offline", "The tracker could not be reached. Check your connection. (${e.message.orEmpty()})".trim())
        }
        if (status in OK_RANGE) {
            return try {
                Res.Ok(TrackerJson.decodeFromString(out, text.ifBlank { "{}" }))
            } catch (_: SerializationException) {
                Res.Fail(status, "bad-answer", "The tracker gave an answer this app does not understand.")
            } catch (_: IllegalArgumentException) {
                Res.Fail(status, "bad-answer", "The tracker gave an answer this app does not understand.")
            }
        }
        val problem = problem(status, text)
        if (problem.signedOut && signedIn) onSignedOut(problem.message)
        return problem
    }

    private suspend inline fun <reified T> get(
        path: String,
        signedIn: Boolean = true,
    ): Res<T> = call(HttpMethod.Get, path, serializer<T>(), null, signedIn)

    private suspend inline fun <reified B, reified T> post(
        path: String,
        body: B,
        signedIn: Boolean = true,
    ): Res<T> = call(HttpMethod.Post, path, serializer<T>(), TrackerJson.encodeToString(serializer<B>(), body), signedIn)

    private suspend inline fun <reified T> postEmpty(path: String): Res<T> = call(HttpMethod.Post, path, serializer<T>(), "{}")

    suspend fun pair(body: PairBody): Res<Pairing> = post("/api/device/pair", body, signedIn = false)

    suspend fun token(
        pairId: String,
        verifier: String,
    ): Res<TokenAnswer> = post("/api/device/token", mapOf("pairId" to pairId, "codeVerifier" to verifier), signedIn = false)

    suspend fun heartbeat(body: BeatBody): Res<Beat> = post("/api/device/heartbeat", body)

    suspend fun consent(): Res<ConsentDoc> = get("/api/device/consent")

    suspend fun answerConsent(body: ConsentBody): Res<JsonObject> = post("/api/device/consent", body)

    suspend fun sync(body: SyncBody): Res<SyncAnswer> = post("/api/device/sync", body)

    suspend fun announceShot(body: ShotBody): Res<ShotState> = post("/api/device/screenshots", body)

    suspend fun shotPart(
        id: String,
        n: Int,
        bytes: ByteArray,
    ): Res<ShotState> = call(HttpMethod.Post, "/api/device/screenshots/$id/parts/$n", serializer(), bytes)

    suspend fun deleteShot(id: String): Res<JsonObject> = postEmpty("/api/device/screenshots/$id/delete")

    /** The bytes of one of the person's own screenshots, whole or [small]; null when it cannot be shown. */
    @Suppress("TooGenericExceptionCaught")
    suspend fun picture(
        id: String,
        small: Boolean,
    ): ByteArray? =
        try {
            val res = http.request(base.trimEnd('/') + "/api/device/screenshots/$id" + if (small) "?size=thumb" else "") { says("image/*", true) }
            if (res.status.value in OK_RANGE) res.bodyAsBytes() else null
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            null
        }

    suspend fun places(body: PlacesBody): Res<JsonObject> = post("/api/device/locations", body)

    /** What is stored about the person's places today. */
    suspend fun myPlaces(): Res<PlaceRows> = get("/api/device/locations")

    suspend fun projects(): Res<Projects> = get("/api/device/projects")

    suspend fun days(
        from: String,
        to: String,
    ): Res<Days> = get("/api/device/days?from=$from&to=$to")

    suspend fun day(day: String): Res<DayDetail> = get("/api/device/day?day=$day")

    suspend fun earnings(): Res<Earnings> = get("/api/device/earnings")

    suspend fun timeZone(zone: String): Res<JsonObject> = post("/api/device/time-zone", mapOf("timeZone" to zone))

    suspend fun claims(): Res<Claims> = get("/api/device/claims")

    suspend fun claim(body: ClaimBody): Res<JsonObject> = post("/api/device/claims", body)

    suspend fun withdraw(id: String): Res<JsonObject> = postEmpty("/api/device/claims/$id/withdraw")

    suspend fun presence(
        state: String,
        note: String,
    ): Res<JsonObject> = post("/api/device/presence", mapOf("state" to state, "note" to note))

    suspend fun attendance(): Res<Attendance> = get("/api/device/attendance")

    suspend fun markAttendance(body: AttendanceBody): Res<Attendance> = post("/api/device/attendance", body)

    suspend fun messages(): Res<Messages> = get("/api/device/messages")

    suspend fun send(
        id: String,
        text: String,
    ): Res<JsonObject> = post("/api/device/messages", mapOf("id" to id, "text" to text))

    suspend fun read(upTo: Long): Res<JsonObject> = post("/api/device/messages/read", mapOf("upTo" to upTo))

    suspend fun notices(): Res<Notices> = get("/api/device/notices")

    suspend fun seen(id: String): Res<JsonObject> = postEmpty("/api/device/notices/$id/seen")

    suspend fun update(version: String): Res<Update> =
        get("/api/device/update?platform=$platform&arch=universal&version=${version.encodeURLParameter()}", signedIn = false)

    suspend fun signOut(): Res<JsonObject> = postEmpty("/api/device/sign-out")

    fun close() = http.close()

    companion object {
        private const val TIMEOUT_MS = 30_000L
        private val OK_RANGE = 200..299

        /** The server's problem as the app shows it: its sentence, else one made from the status. */
        fun problem(
            status: Int,
            text: String,
        ): Res.Fail {
            val obj =
                try {
                    TrackerJson.parseToJsonElement(text).jsonObject
                } catch (_: SerializationException) {
                    null
                } catch (_: IllegalArgumentException) {
                    null
                }
            val str = { key: String -> (obj?.get(key) as? JsonPrimitive)?.contentOrNull.orEmpty() }
            val fields =
                (obj?.get("fields") as? JsonObject)
                    ?.mapNotNull { (k, v) -> (v as? JsonPrimitive)?.contentOrNull?.let { k to it } }
                    ?.toMap()
                    .orEmpty()
            val message =
                str("error").ifEmpty {
                    if (status == 429) "Too many requests. The app tries again in a minute." else "The tracker answered $status."
                }
            return Res.Fail(status, str("code"), message, fields)
        }
    }
}
