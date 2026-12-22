package cloud.dashapp.laundry

import io.ktor.client.engine.HttpClientEngine
import io.ktor.client.engine.mock.MockEngine
import io.ktor.client.engine.mock.MockRequestHandleScope
import io.ktor.client.engine.mock.respond
import io.ktor.client.request.HttpRequestData
import io.ktor.client.request.HttpResponseData
import io.ktor.http.HttpHeaders
import io.ktor.http.HttpStatusCode
import io.ktor.http.content.TextContent
import io.ktor.http.headersOf

/**
 * The laundry portal (and the super-admin's token route) in memory: answers by "METHOD path?query"; records each
 * request with its headers and body. [offline] makes every call fail as a lost connection does.
 */
class FakePortal {
    val routes = mutableMapOf<String, Pair<Int, String>>()
    val seen = mutableListOf<HttpRequestData>()
    var offline = false

    val log: List<String> get() = seen.map { "${it.method.value} ${it.url.encodedPathAndQuery}" }

    fun on(
        key: String,
        body: String,
        status: Int = 200,
    ) {
        routes[key] = status to body
    }

    val engine: HttpClientEngine =
        MockEngine { req -> answer(req) }

    private fun MockRequestHandleScope.answer(req: HttpRequestData): HttpResponseData {
        seen += req
        if (offline) throw IllegalStateException("No connection")
        val key = "${req.method.value} ${req.url.encodedPathAndQuery}"
        val (status, body) = routes[key] ?: (404 to """{"error":"No route $key"}""")
        return respond(body, HttpStatusCode.fromValue(status), headersOf(HttpHeaders.ContentType, "application/json"))
    }

    fun bodyOf(i: Int): String = (seen[i].body as? TextContent)?.text.orEmpty()

    fun last(key: String): HttpRequestData = seen.last { "${it.method.value} ${it.url.encodedPathAndQuery}" == key }
}

/** `GET /api/session` of a rider who works for two laundries. */
const val SESSION =
    """{"user":{"email":"ravi@fresh.in","name":"Ravi Kumar","admin":false},
        "orgs":[{"slug":"fresh","name":"Fresh Laundry","role":"member"},{"slug":"sparkle","name":"Sparkle","role":"member"}],
        "logout":"https://app.dashapp.cloud/signout"}"""

/** A session key as the customer API hands it out (48 characters). */
const val KEY = "k".repeat(48)

/** A small SDUI screen: a title, and a link that opens [linkRoute]. */
fun screen(
    id: String,
    text: String,
    linkRoute: String = "order/o1",
) = """{"schema":1,"id":"$id","root":{"type":"column","children":[{"type":"text","text":"$text","style":"title"},
       {"type":"link","text":"Open order","onClick":[{"type":"navigate","route":"$linkRoute"}]}]}}"""

class FakePlatform(
    override val flavour: Flavour,
    override val store: SecureStore,
    override val engine: HttpClientEngine,
    override val laundry: String = "",
) : Platform {
    val opened = mutableListOf<String>()

    override fun openUrl(url: String) {
        opened += url
    }
}

/** The customer API scripted call by call, for the sign-in steps. */
class FakeAuth : CustomerAuth {
    val codes = ArrayDeque<CallResult>()
    val verifies = ArrayDeque<CallResult>()
    val calls = mutableListOf<String>()
    var fail = false

    override suspend fun sendCode(
        org: String,
        contact: String,
    ): CallResult {
        calls += "code $org $contact"
        if (fail) throw IllegalStateException("No connection")
        return codes.removeFirst()
    }

    override suspend fun verify(
        org: String,
        contact: String,
        code: String,
        name: String,
    ): CallResult {
        calls += "verify $org $contact $code $name".trim()
        if (fail) throw IllegalStateException("No connection")
        return verifies.removeFirst()
    }
}
