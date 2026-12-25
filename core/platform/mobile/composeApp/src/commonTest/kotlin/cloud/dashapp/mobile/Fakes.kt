package cloud.dashapp.mobile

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
 * A portal, Customers, Mobile Apps and the super-admin's token route in memory: answers by "METHOD path?query"; records each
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

/** `GET /api/session` of somebody who works for two laundries. */
const val SESSION =
    """{"user":{"email":"ravi@fresh.in","name":"Ravi Kumar","admin":false},
        "orgs":[{"slug":"fresh","name":"Fresh Laundry","role":"member"},{"slug":"sparkle","name":"Sparkle","role":"member"}],
        "logout":"https://app.dashapp.cloud/signout"}"""

/** A session key as the customer API hands it out (48 characters). */
val KEY = "k".repeat(48)

/** A small SDUI screen: a title, and a link that opens [linkRoute]. */
fun screen(
    id: String,
    text: String,
    linkRoute: String = "order/o1",
) = """{"schema":1,"id":"$id","root":{"type":"column","children":[{"type":"text","text":"$text","style":"title"},
       {"type":"link","text":"Open order","onClick":[{"type":"navigate","route":"$linkRoute"}]}]}}"""

class FakePlatform(
    override val brand: Brand,
    override val store: SecureStore,
    override val engine: HttpClientEngine,
    override val language: String = "en-IN",
    /** The first start on this phone, which begins with the tour. */
    first: Boolean = false,
) : Platform {
    init {
        if (!first) store[SecureStore.TOUR] = "seen"
    }

    constructor(kind: Kind, store: SecureStore, engine: HttpClientEngine, org: String = "") : this(Brand(kind, kind.id, org), store, engine)

    override val system = "android"
    override val model = "Pixel 8"
    override val os = "Android 15"

    /** What hears of a crash. */
    var told: ((Throwable) -> Unit)? = null
    val opened = mutableListOf<String>()
    var place: Place? = null

    override fun onCrash(told: (Throwable) -> Unit) {
        this.told = told
    }

    override fun openUrl(url: String) {
        opened += url
    }

    override fun share(
        text: String,
        url: String,
    ) {
        opened += "share $text $url"
    }

    override fun openFile(
        name: String,
        bytes: ByteArray,
    ) {
        opened += "$name ${bytes.decodeToString()}"
    }

    override suspend fun locate(): Place? = place

    override suspend fun photo(): ByteArray? = "a photo".encodeToByteArray()
}

/** The customer API scripted call by call, for the sign-in steps. */
class FakeAuth : CustomerAuth {
    val codes = ArrayDeque<CallResult>()
    val verifies = ArrayDeque<CallResult>()
    val calls = mutableListOf<String>()
    var fail = false

    override suspend fun sendCode(
        org: String,
        phone: String,
    ): CallResult {
        calls += "code $org $phone"
        if (fail) throw IllegalStateException("No connection")
        return codes.removeFirst()
    }

    override suspend fun verify(
        org: String,
        phone: String,
        code: String,
        name: String,
        referral: String,
    ): CallResult {
        calls += "verify $org $phone $code $name $referral".trim()
        if (fail) throw IllegalStateException("No connection")
        return verifies.removeFirst()
    }
}
