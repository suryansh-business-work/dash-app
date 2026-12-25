package cloud.dashapp.mobile

import cloud.dashapp.sdui.Reply
import cloud.dashapp.sdui.SduiJson
import cloud.dashapp.sdui.compose.SduiClient
import io.ktor.client.HttpClient
import io.ktor.client.engine.HttpClientEngine
import io.ktor.client.plugins.HttpSend
import io.ktor.client.plugins.HttpTimeout
import io.ktor.client.plugins.plugin
import io.ktor.client.request.HttpRequestBuilder
import io.ktor.client.request.forms.MultiPartFormDataContent
import io.ktor.client.request.forms.formData
import io.ktor.client.request.header
import io.ktor.client.request.request
import io.ktor.client.request.setBody
import io.ktor.client.statement.bodyAsBytes
import io.ktor.client.statement.bodyAsText
import io.ktor.http.ContentType
import io.ktor.http.Headers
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

/** The signed-in person and the organizations they may open the app's portal in (`GET /api/session`). */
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

/** What the Mobile Apps portal says about this version (`POST …/hello`). */
@Serializable
data class Hello(
    /** `none`, `offer` or `must`. */
    val update: String = "none",
    val note: String = "",
    val storeUrl: String = "",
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

/**
 * The addresses of a [kind]. Screens name requests by absolute path (`/api/...`); they resolve against its portal, but for
 * what another portal has. The path alone decides that, so it holds for screens, lists, writes, uploads and files alike:
 * - customers: the `profile` and `inbox` screens and `/api/public/customers/...` are the Customers portal's, the `help`
 *   screens and `/api/public/support/...` the Support portal's;
 * - CRM: the `notetaker` screens and the note taker's and assistant's paths are the AI portal's.
 */
class Endpoints(
    private val kind: Kind,
    private val base: String = kind.base,
    val auth: String = Config.AUTH_URL,
    val customers: String = Config.CUSTOMERS_URL,
    val mobile: String = Config.MOBILE_URL,
    private val ai: String = Config.AI_URL,
    private val support: String = Config.SUPPORT_URL,
) {
    /** The other portals that get the sign-in of this kind. */
    private val others: List<String> =
        when {
            !kind.staff -> listOf(customers, support)
            kind == Kind.Crm -> listOf(ai)
            else -> emptyList()
        }

    /** The address one of the [others] has for [path], or null when [path] is the app's own portal's. */
    private fun elsewhere(path: String): String? =
        when {
            !kind.staff -> sharedPath(path)
            kind == Kind.Crm -> aiPath(path)?.let { ai.trimEnd('/') + it }
            else -> null
        }

    /** What every customer app has alike. */
    private fun sharedPath(path: String): String? {
        val shared = SHARED.matchEntire(path)?.destructured
        val there =
            shared?.let { (org, route, rest) ->
                val api = if (route == "help") SUPPORT_API else CUSTOMERS_API
                "$api$org/me/screens/$route$rest"
            } ?: path
        return when {
            there.startsWith(CUSTOMERS_API) -> customers.trimEnd('/') + there
            there.startsWith(SUPPORT_API) -> support.trimEnd('/') + there
            else -> null
        }
    }

    private fun aiPath(path: String): String? =
        if (AI_API.containsMatchIn(path)) {
            path
        } else {
            NOTETAKER.matchEntire(path)?.destructured?.let { (org, route, query) ->
                "/api/o/$org/notetaker/screens/${route.ifEmpty { "home" }}$query"
            }
        }

    /** [url] as the app requests it: full URLs stay, paths are completed with the portal's address. */
    fun resolve(url: String): String {
        val u = url.trim()
        if (u.startsWith("https://") || u.startsWith("http://")) return u
        val path = if (u.startsWith("/")) u else "/$u"
        return elsewhere(path) ?: (base.trimEnd('/') + path)
    }

    /** True when [url] (already resolved) may get the sign-in: the app's portal, and the [others] of its kind. */
    fun isOwn(url: String): Boolean =
        (others + base).map { it.trimEnd('/') }.any { root ->
            url == root || url.startsWith("$root/") || url.startsWith("$root?")
        }

    /** Where `ScreenHost` asks for `<screens>/<route>`. */
    fun screens(org: String): String = if (kind.staff) "/api/o/$org/${kind.api}/screens" else "/api/public/${kind.api}/$org/me/screens"

    /** The sign-in of an organization's customers. */
    fun customer(org: String): String = "$customers$CUSTOMERS_API$org"

    private companion object {
        const val CUSTOMERS_API = "/api/public/customers/"
        const val SUPPORT_API = "/api/public/support/"
        val SHARED = Regex("/api/public/[^/?]+/([^/?]+)/me/screens/(profile|inbox|help)((?:[/?].*)?)")
        val NOTETAKER = Regex("/api/o/([^/?]+)/crm/screens/notetaker(?:/([^?]*))?(\\?.*)?")

        /** What only the AI portal answers. `/api/o/{org}/ai/...` is not in it: every portal has that for its own prompts. */
        val AI_API = Regex("^/api/o/[^/?]+/(notetaker|assistant)([/?]|$)")
    }
}

/** The auth header of each app: staff send their DashApp token, customers their session. */
object AuthHeaders {
    const val SESSION_HEADER = "x-customer-session"
    const val WRITE_GUARD = "x-portal-request"

    /** The header pair to send, or null when not signed in. */
    fun of(
        kind: Kind,
        store: SecureStore,
    ): Pair<String, String>? =
        if (kind.staff) {
            store[SecureStore.TOKEN]?.takeIf { it.isNotEmpty() }?.let { HttpHeaders.Authorization to "Bearer $it" }
        } else {
            store[SecureStore.SESSION]?.takeIf { it.isNotEmpty() }?.let { SESSION_HEADER to it }
        }
}

/**
 * Every request carries the app's auth header ([AuthHeaders]); writes add `x-portal-request: 1`, the portals' write
 * guard (the customer APIs sit behind it too). A 401 calls [onUnauthorized]: the app signs out.
 */
class Api(
    engine: HttpClientEngine,
    private val brand: Brand,
    private val store: SecureStore,
    private val onUnauthorized: () -> Unit,
    private val endpoints: Endpoints = Endpoints(brand.kind),
    val language: () -> String = { "" },
    private val words: () -> Words = { Words.English },
    private val camera: suspend () -> ByteArray? = { null },
) : SduiClient,
    CustomerAuth {
    private val http =
        HttpClient(engine) {
            expectSuccess = false
            install(HttpTimeout) {
                requestTimeoutMillis = TIMEOUT_MS
                socketTimeoutMillis = TIMEOUT_MS
            }
        }.apply {
            // A redirect repeats the headers; the sign-in does not go along to another host.
            plugin(HttpSend).intercept { request ->
                if (!endpoints.isOwn(request.url.buildString())) {
                    request.headers.remove(HttpHeaders.Authorization)
                    request.headers.remove(AuthHeaders.SESSION_HEADER)
                }
                execute(request)
            }
        }

    /** The sign-in for [url], which another host never gets. */
    private fun authFor(url: String): Pair<String, String>? = if (endpoints.isOwn(url)) AuthHeaders.of(brand.kind, store) else null

    override suspend fun request(
        method: String,
        url: String,
        body: JsonElement?,
    ): Reply {
        val target = endpoints.resolve(url)
        val reply = send(method, target, body, authFor(target))
        if (reply.status == UNAUTHORIZED && endpoints.isOwn(target)) onUnauthorized()
        return reply
    }

    override suspend fun photo(): ByteArray? = camera()

    override suspend fun picture(url: String): ByteArray? = file(url)?.second

    override suspend fun upload(
        url: String,
        name: String,
        bytes: ByteArray,
    ): Reply {
        val target = endpoints.resolve(url)
        val part =
            formData {
                append(
                    "file",
                    bytes,
                    Headers.build { append(HttpHeaders.ContentDisposition, "filename=\"$name\"") },
                )
            }
        return replied(target, authFor(target)) { setBody(MultiPartFormDataContent(part)) }
    }

    /** A file of the portal, fetched with the sign-in: its name and content, or null when it does not come. */
    suspend fun file(url: String): Pair<String, ByteArray>? {
        val target = endpoints.resolve(url)
        val res =
            http.request(target) {
                spoken()
                authFor(target)?.let { header(it.first, it.second) }
            }
        if (res.status.value != OK) return null
        val named = res.headers[HttpHeaders.ContentDisposition]?.let { FILE_NAME.find(it)?.groupValues?.get(1) }
        return (named ?: target.substringBefore('?').substringAfterLast('/')) to res.bodyAsBytes()
    }

    /** Tells the server which language the person reads. */
    private fun HttpRequestBuilder.spoken() = language().let { if (it.isNotEmpty()) header(HttpHeaders.AcceptLanguage, it) }

    /** One call; no 401 handling, so sign-in calls can answer their own problems. */
    private suspend fun send(
        method: String,
        url: String,
        body: JsonElement?,
        auth: Pair<String, String>?,
    ): Reply {
        val verb = HttpMethod.parse(method.uppercase())
        return replied(url, auth, verb) {
            if (verb != HttpMethod.Get) setBody(TextContent(body?.toString() ?: "{}", ContentType.Application.Json))
        }
    }

    private suspend fun replied(
        url: String,
        auth: Pair<String, String>?,
        verb: HttpMethod = HttpMethod.Post,
        more: HttpRequestBuilder.() -> Unit,
    ): Reply {
        val res =
            http.request(url) {
                method = verb
                header(HttpHeaders.Accept, "application/json")
                spoken()
                auth?.let { header(it.first, it.second) }
                if (verb != HttpMethod.Get) header(AuthHeaders.WRITE_GUARD, "1")
                more()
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
        val reply = send("POST", "${endpoints.auth}/api/auth/token", body, null)
        val grant =
            if (reply.status == OK) runCatching { SduiJson.decodeFromJsonElement<TokenGrant>(reply.body) }.getOrNull() else null
        if (grant != null && grant.token.isNotEmpty()) return PasswordResult.Granted(grant.token)
        // A 200 without a token is no answer to show; anything else carries the server's own words.
        return PasswordResult.Refused(if (reply.ok) words()(Word.SignInFailed) else problem(reply, words()).message)
    }

    /** Staff: who is signed in and their organizations. */
    suspend fun session(): Session {
        val reply = request("GET", "/api/session", null)
        if (!reply.ok) throw ApiException(reply.status, problem(reply, words()).message)
        return SduiJson.decodeFromJsonElement(reply.body)
    }

    /** Customer: asks for a 6-digit code on their phone, or by an email they confirmed. */
    override suspend fun sendCode(
        org: String,
        phone: String,
    ): CallResult {
        val reply = send("POST", "${endpoints.customer(org)}/code", buildJsonObject { put(contact(phone), phone) }, null)
        return if (reply.ok) CallResult.Done("") else problem(reply, words())
    }

    /** Customer: checks the code; a new customer also sends their [name]. Done carries the session key. */
    override suspend fun verify(
        org: String,
        phone: String,
        code: String,
        name: String,
        referral: String,
    ): CallResult {
        val body =
            buildJsonObject {
                put(contact(phone), phone)
                put("code", code)
                if (name.isNotEmpty()) put("name", name)
                if (referral.isNotEmpty()) put("referral", referral)
                put("app", appName)
            }
        return keyOf(send("POST", "${endpoints.customer(org)}/verify", body, null))
    }

    private fun contact(typed: String) = if ('@' in typed) "email" else "phone"

    /** Which app the server is told somebody signs in with. */
    private val appName = if (brand.market) Market.APP else brand.name

    /** Customer: a session at [org] on the word of [from], where they have [session]. */
    suspend fun hop(
        org: String,
        from: String,
        session: String,
    ): CallResult {
        val body =
            buildJsonObject {
                put("from", from)
                put("app", appName)
            }
        return keyOf(send("POST", "${endpoints.customer(org)}/hop", body, AuthHeaders.SESSION_HEADER to session))
    }

    private fun keyOf(reply: Reply): CallResult {
        if (!reply.ok) return problem(reply, words())
        val session = ((reply.body as? JsonObject)?.get("session") as? JsonPrimitive)?.contentOrNull.orEmpty()
        return if (session.isEmpty()) CallResult.Problem(reply.status, "", words()(Word.SignInFailed)) else CallResult.Done(session)
    }

    /** Customer: ends the open [session] on the server too. Failures are ignored: the app forgets the session anyway. */
    suspend fun logout(
        org: String,
        session: String? = null,
    ) {
        val auth = session?.let { AuthHeaders.SESSION_HEADER to it } ?: AuthHeaders.of(brand.kind, store) ?: return
        send("POST", "${endpoints.customer(org)}/me/logout", null, auth)
    }

    /** Tells the Mobile Apps portal which version this phone has, and hears whether there is a newer one. */
    suspend fun hello(
        device: String,
        system: String,
    ): Hello? {
        val body =
            buildJsonObject {
                put("device", device)
                put("platform", system)
                put("version", brand.version)
                put("language", language())
            }
        val reply = send("POST", "${endpoints.mobile}/api/public/mobile/${brand.org}/apps/${brand.code}/hello", body, null)
        return if (reply.ok) runCatching { SduiJson.decodeFromJsonElement<Hello>(reply.body) }.getOrNull() else null
    }

    /** Tells the Mobile Apps portal what broke ([Crashes.report]); answers the status. */
    suspend fun crashes(report: JsonObject): Int =
        send("POST", "${endpoints.mobile}/api/public/mobile/${brand.org}/apps/${brand.code}/crashes", report, null).status

    fun close() = http.close()

    companion object {
        private const val UNAUTHORIZED = 401
        private const val OK = 200
        private const val TIMEOUT_MS = 30_000L
        private val FILE_NAME = Regex("filename=\"([^\"/\\\\]+)\"")

        /** The server's problem: the first field error (and its field), else the error, else the status. */
        fun problem(
            reply: Reply,
            words: Words = Words.English,
        ): CallResult.Problem {
            val obj = reply.body as? JsonObject
            val first = (obj?.get("fields") as? JsonObject)?.entries?.firstOrNull()
            val fieldText = (first?.value as? JsonPrimitive)?.contentOrNull
            val error = (obj?.get("error") as? JsonPrimitive)?.contentOrNull.orEmpty()
            val message = fieldText ?: error.ifEmpty { words(Word.ServerAnswered, reply.status) }
            val field = if (fieldText != null) first?.key.orEmpty() else ""
            return CallResult.Problem(reply.status, field, message)
        }
    }
}

/** What a customer API call gave. */
sealed interface CallResult {
    /** It worked; [value] is the session key of a verified code, empty for a sent one. */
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
