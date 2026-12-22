package cloud.dashapp.laundry

import cloud.dashapp.sdui.Reply
import cloud.dashapp.sdui.SduiJson
import cloud.dashapp.sdui.compose.SduiClient
import io.ktor.client.HttpClient
import io.ktor.client.engine.HttpClientEngine
import io.ktor.client.plugins.HttpTimeout
import io.ktor.client.request.header
import io.ktor.client.request.request
import io.ktor.client.request.setBody
import io.ktor.client.statement.bodyAsText
import io.ktor.http.ContentType
import io.ktor.http.HttpHeaders
import io.ktor.http.HttpMethod
import io.ktor.http.content.TextContent
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.put

/** The signed-in worker or rider and the organizations they may open the laundry portal in (`GET /api/session`). */
@Serializable
data class Session(
    val user: SessionUser,
    val orgs: List<SessionOrg> = emptyList(),
)

@Serializable
data class SessionUser(
    val email: String,
    val name: String = "",
)

@Serializable
data class SessionOrg(
    val slug: String,
    val name: String,
    val role: String = "member",
)

/** The super-admin's answer to an email and password (`POST /api/auth/token`). */
@Serializable
data class TokenGrant(
    val token: String = "",
)

/** What a password sign-in gave: a token, or the problem to show. */
sealed interface PasswordResult {
    data class Granted(
        val token: String,
    ) : PasswordResult

    data class Refused(
        val message: String,
    ) : PasswordResult
}

/** A failed call the app shows as it is. */
class ApiException(
    val status: Int,
    message: String,
) : Exception(message)

/** The laundry portal's addresses. Screens name requests by absolute path (`/api/...`); they resolve against [base]. */
object Endpoints {
    /** [url] as the app requests it: full URLs stay, paths are completed with [base]. */
    fun resolve(
        url: String,
        base: String = Config.BASE_URL,
    ): String {
        val u = url.trim()
        return when {
            u.startsWith("https://") || u.startsWith("http://") -> u
            u.startsWith("/") -> base.trimEnd('/') + u
            else -> base.trimEnd('/') + "/" + u
        }
    }

    /** True when [url] (already resolved) is on the laundry portal at [base]. */
    fun isOwn(
        url: String,
        base: String = Config.BASE_URL,
    ): Boolean {
        val root = base.trimEnd('/')
        return url == root || url.startsWith("$root/") || url.startsWith("$root?")
    }

    /** Where `ScreenHost` asks for `<screensUrl>/<route>`. */
    fun screens(
        flavour: Flavour,
        org: String,
    ): String = if (flavour.staff) "/api/o/$org/laundry/screens" else "${customer(org)}/me/screens"

    /** The customer API of one laundry (no DashApp account). */
    fun customer(org: String): String = "/api/public/laundry/$org"
}

/** The auth header of each app: staff send their DashApp token, customers their laundry session. */
object AuthHeaders {
    const val SESSION_HEADER = "x-laundry-session"
    const val WRITE_GUARD = "x-portal-request"

    /** The header pair to send, or null when not signed in. */
    fun of(
        flavour: Flavour,
        store: SecureStore,
    ): Pair<String, String>? =
        if (flavour.staff) {
            store[SecureStore.TOKEN]?.takeIf { it.isNotEmpty() }?.let { HttpHeaders.Authorization to "Bearer $it" }
        } else {
            store[SecureStore.SESSION]?.takeIf { it.isNotEmpty() }?.let { SESSION_HEADER to it }
        }
}

/**
 * Every request carries the app's auth header ([AuthHeaders]); writes add `x-portal-request: 1`, the portal's write
 * guard (the customer API sits behind it too). A 401 calls [onUnauthorized]: the app signs out.
 */
class LaundryApi(
    engine: HttpClientEngine,
    private val flavour: Flavour,
    private val store: SecureStore,
    private val onUnauthorized: () -> Unit,
    private val base: String = Config.BASE_URL,
    private val authBase: String = Config.AUTH_URL,
) : SduiClient,
    CustomerAuth {
    private val http =
        HttpClient(engine) {
            expectSuccess = false
            install(HttpTimeout) {
                requestTimeoutMillis = TIMEOUT_MS
                socketTimeoutMillis = TIMEOUT_MS
            }
        }

    override suspend fun request(
        method: String,
        url: String,
        body: JsonElement?,
    ): Reply {
        val target = Endpoints.resolve(url, base)
        // The token or session goes only to the laundry portal, never to another host a screen names.
        val own = Endpoints.isOwn(target, base)
        val reply = send(method, target, body, if (own) AuthHeaders.of(flavour, store) else null)
        if (own && reply.status == UNAUTHORIZED) onUnauthorized()
        return reply
    }

    /** One call; no 401 handling, so sign-in calls can answer their own problems. */
    private suspend fun send(
        method: String,
        url: String,
        body: JsonElement?,
        auth: Pair<String, String>?,
    ): Reply {
        val res =
            http.request(url) {
                this.method = HttpMethod.parse(method.uppercase())
                header(HttpHeaders.Accept, "application/json")
                auth?.let { header(it.first, it.second) }
                if (this.method != HttpMethod.Get) {
                    header(AuthHeaders.WRITE_GUARD, "1")
                    setBody(TextContent(body?.toString() ?: "{}", ContentType.Application.Json))
                }
            }
        val text = res.bodyAsText()
        val json =
            try {
                if (text.isBlank()) JsonNull else SduiJson.parseToJsonElement(text)
            } catch (_: SerializationException) {
                JsonNull
            }
        return Reply(res.status.value, json)
    }

    /** Staff: trades an email and password for a DashApp token at the super-admin. */
    suspend fun passwordToken(
        email: String,
        password: String,
    ): PasswordResult {
        val body =
            buildJsonObject {
                put("email", email)
                put("password", password)
            }
        val reply = send("POST", "$authBase/api/auth/token", body, null)
        val grant =
            if (reply.status == OK) runCatching { SduiJson.decodeFromJsonElement<TokenGrant>(reply.body) }.getOrNull() else null
        if (grant != null && grant.token.isNotEmpty()) return PasswordResult.Granted(grant.token)
        // A 200 without a token is no answer to show; anything else carries the server's own words.
        return PasswordResult.Refused(if (reply.ok) "Sign-in failed. Try again." else problem(reply).message)
    }

    /** Staff: who is signed in and their organizations. */
    suspend fun session(): Session {
        val reply = request("GET", "/api/session", null)
        if (!reply.ok) throw ApiException(reply.status, problem(reply).message)
        return SduiJson.decodeFromJsonElement(reply.body)
    }

    /** Customer: asks for a 6-digit code by WhatsApp (phone) or email. */
    override suspend fun sendCode(
        org: String,
        contact: String,
    ): CallResult {
        val reply = send("POST", Endpoints.resolve("${Endpoints.customer(org)}/code", base), buildJsonObject { put("contact", contact) }, null)
        if (!reply.ok) return problem(reply)
        val channel = ((reply.body as? JsonObject)?.get("channel") as? JsonPrimitive)?.contentOrNull.orEmpty()
        return CallResult.Done(channel)
    }

    /** Customer: checks the code; a new customer also sends their [name]. Done carries the session key. */
    override suspend fun verify(
        org: String,
        contact: String,
        code: String,
        name: String,
    ): CallResult {
        val body =
            buildJsonObject {
                put("contact", contact)
                put("code", code)
                if (name.isNotEmpty()) put("name", name)
            }
        val reply = send("POST", Endpoints.resolve("${Endpoints.customer(org)}/verify", base), body, null)
        if (!reply.ok) return problem(reply)
        val session = ((reply.body as? JsonObject)?.get("session") as? JsonPrimitive)?.contentOrNull.orEmpty()
        return if (session.isEmpty()) CallResult.Problem(reply.status, "", "Sign-in failed. Try again.") else CallResult.Done(session)
    }

    /** Customer: ends the session on the server too. Failures are ignored: the app forgets the session anyway. */
    suspend fun logout(org: String) {
        val auth = AuthHeaders.of(Flavour.Customer, store) ?: return
        send("POST", Endpoints.resolve("${Endpoints.customer(org)}/me/logout", base), null, auth)
    }

    fun close() = http.close()

    companion object {
        private const val UNAUTHORIZED = 401
        private const val OK = 200
        private const val TIMEOUT_MS = 30_000L

        /** The server's problem: the first field error (and its field), else the error, else the status. */
        fun problem(reply: Reply): CallResult.Problem {
            val obj = reply.body as? JsonObject
            val first = (obj?.get("fields") as? JsonObject)?.entries?.firstOrNull()
            val fieldText = (first?.value as? JsonPrimitive)?.contentOrNull
            val error = (obj?.get("error") as? JsonPrimitive)?.contentOrNull.orEmpty()
            val message = fieldText ?: error.ifEmpty { "The server answered ${reply.status}." }
            val field = if (fieldText != null) first?.key.orEmpty() else ""
            return CallResult.Problem(reply.status, field, message)
        }
    }
}

/** What a customer API call gave. */
sealed interface CallResult {
    /** It worked; [value] is the channel of a sent code or the session key of a verified one. */
    data class Done(
        val value: String,
    ) : CallResult

    /** It did not; [field] names the form field the server blamed, if any. */
    data class Problem(
        val status: Int,
        val field: String,
        val message: String,
    ) : CallResult
}
