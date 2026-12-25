package cloud.dashapp.tracker

import io.ktor.client.engine.HttpClientEngine
import io.ktor.client.engine.mock.MockEngine
import io.ktor.client.engine.mock.MockEngineConfig
import io.ktor.client.engine.mock.MockRequestHandleScope
import io.ktor.client.engine.mock.respond
import io.ktor.client.request.HttpRequestData
import io.ktor.client.request.HttpResponseData
import io.ktor.http.HttpHeaders
import io.ktor.http.HttpStatusCode
import io.ktor.http.content.ByteArrayContent
import io.ktor.http.content.TextContent
import io.ktor.http.headersOf
import kotlinx.coroutines.Dispatchers

/**
 * The Time Tracker portal's device API in memory: answers by "METHOD path?query" (the path without `/api/device`);
 * a list of answers is used one after the other, the last one stays. Records each request. [offline] fails every call.
 */
class FakePortal {
    private val routes = mutableMapOf<String, ArrayDeque<Pair<Int, String>>>()
    val seen = mutableListOf<HttpRequestData>()
    var offline = false

    val log: List<String> get() = seen.map { key(it) }

    fun on(
        key: String,
        body: String,
        status: Int = 200,
    ) {
        routes[key] = ArrayDeque(listOf(status to body))
    }

    /** Answers one after the other; the last one stays. */
    fun then(
        key: String,
        body: String,
        status: Int = 200,
    ) {
        routes.getOrPut(key) { ArrayDeque() }.addLast(status to body)
    }

    private fun key(req: HttpRequestData) = "${req.method.value} ${req.url.encodedPathAndQuery.removePrefix("/api/device")}"

    /** Answers on the caller's thread, so the tests' virtual time decides every wait. */
    val engine: HttpClientEngine =
        MockEngine(
            MockEngineConfig().apply {
                dispatcher = Dispatchers.Unconfined
                addHandler { req -> answer(req) }
            },
        )

    private fun MockRequestHandleScope.answer(req: HttpRequestData): HttpResponseData {
        seen += req
        if (offline) throw IllegalStateException("No connection")
        val queue = routes[key(req)]
        val (status, body) =
            when {
                // Unless a test says otherwise, a sync stores everything it carries.
                queue == null && key(req) == "POST /sync" -> 200 to stored((req.body as TextContent).text)
                queue == null -> 404 to """{"error":"No route ${key(req)}","code":"not-found"}"""
                queue.size > 1 -> queue.removeFirst()
                else -> queue.first()
            }
        return respond(body, HttpStatusCode.fromValue(status), headersOf(HttpHeaders.ContentType, "application/json"))
    }

    private fun stored(text: String): String {
        val body = TrackerJson.decodeFromString(SyncBody.serializer(), text)
        val answer =
            SyncAnswer(
                sessions = body.sessions.map { ItemStatus(it.id, "stored") },
                intervals = body.intervals.map { ItemStatus(it.id, "stored") },
            )
        return TrackerJson.encodeToString(SyncAnswer.serializer(), answer)
    }

    fun bodyOf(key: String): String =
        seen.last { key(it) == key }.body.let { (it as? TextContent)?.text ?: (it as? ByteArrayContent)?.bytes()?.decodeToString().orEmpty() }

    fun count(key: String): Int = log.count { it == key }
}

class FakePlatform(
    override val engine: HttpClientEngine,
    override val store: SecureStore = MemoryStore(),
    override val capabilities: Capabilities = Capabilities(background = true, screenshots = true, webcam = true),
) : Platform {
    var clock = 1_790_000_000_000L
    var using = true
    var allowCapture = true
    var shot: Shot? = Shot(ByteArray(300) { it.toByte() }, 1280, 720, ByteArray(4), blurred = false, webcam = true)
    private var seed = 0
    val opened = mutableListOf<String>()
    val alive = mutableListOf<String>()
    val announced = mutableListOf<Boolean>()
    val specs = mutableListOf<ShotSpec>()

    override val facts = PhoneFacts("Pixel 8", "android", "1.0.0", "Android", "16", "en-IN", "Asia/Kolkata")

    override fun now(): Long = clock

    override fun randomBytes(count: Int): ByteArray = ByteArray(count) { (seed++ * 7 + it).toByte() }

    override fun openUrl(url: String) {
        opened += url
    }

    override fun inUse(): Boolean = using

    override fun keepAlive(
        on: Boolean,
        text: String,
    ) {
        alive += if (on) "on $text" else "off"
    }

    override suspend fun allowScreenCapture(): Boolean = allowCapture

    override suspend fun capture(spec: ShotSpec): Shot? {
        specs += spec
        return shot
    }

    override fun announceCapture(sound: Boolean) {
        announced += sound
    }

    val reminders = mutableListOf<String>()
    var mayPlace = true
    var here: Place? = Place(38.72, -9.14, 40.0)
    val shared = mutableListOf<Pair<String, String>>()
    var settingsOpened = 0

    override fun remind(text: String) {
        reminders += text
    }

    override suspend fun allowPlace(): Boolean = mayPlace

    override suspend fun place(): Place? = here.takeIf { mayPlace }

    override fun permissions(): List<PhonePermission> = listOf(PhonePermission("location", "Location", "For attendance.", mayPlace))

    override suspend fun grant(id: String) {
        mayPlace = true
    }

    override fun openAppSettings() {
        settingsOpened++
    }

    override fun share(
        name: String,
        text: String,
    ) {
        shared += name to text
    }

    override fun timeZones(): List<String> = listOf("Asia/Kolkata", "Europe/Lisbon")

    override fun utcOffsetMs(at: Long): Long = 19_800_000
}

const val TODAY = "2026-09-21"

/** A heartbeat answer; [extra] replaces top-level fields. */
fun beat(
    ok: Boolean = true,
    accepted: Boolean = true,
    settings: String = SETTINGS,
    extra: String = "",
) = """{"serverNow":1790000000120,"clockOffsetMs":120,"person":{"email":"ana@acme.example","name":"Ana Silva","timeZone":"Asia/Kolkata"},
    "org":{"slug":"acme","name":"Acme","login":"acme"},
    "mayRecord":{"ok":$ok,"code":${if (ok) "null" else "\"attendance\""},"message":${if (ok) "null" else "\"Mark your attendance first.\""}},
    "consent":{"version":"c_1","accepted":$accepted,"acceptedAt":null},"settings":$settings,
    "today":{"day":"$TODAY","endsAt":1790031600000,"targetMs":28800000,"activeMs":7200000,"idleMs":600000,"offComputerMs":0,"present":true,"dayOff":null},
    "presence":{"state":"working","note":"","since":0},"session":null,"projectsVersion":"p_1",
    "notices":[{"id":"n1","title":"Maintenance","text":"Tonight at 20:00.","from":"Lee","at":1}],"unreadMessages":1,
    "update":{"available":false,"required":false,"version":"1.0.0"}$extra}"""

const val SETTINGS =
    """{"version":7,"intervalMinutes":10,"syncMinutes":5,
    "screenshots":{"perInterval":1,"random":false,"blur":false,"maxWidth":1280,"quality":80,"sound":true,"inApp":true},
    "webcam":{"enabled":true,"corner":"bottom-right"},"idle":{"afterSeconds":300,"pauseMinutes":15},
    "offComputer":{"enabled":true,"maxDaysBack":30,"reasons":[{"value":"meeting","label":"Meeting"}]},
    "deleteScreenshots":{"allowed":true,"withinMinutes":60},"askAttendance":true,"consentName":false}"""

const val CONSENT =
    """{"version":"c_1","title":"Before you track time with Acme","text":"We bill projects.\n\nAsk Lee.",
    "facts":[{"key":"screenshots","text":"1 screenshot every 10 minutes."}],"accepted":false,"acceptedAt":null,"nameRequired":true}"""

const val PROJECTS =
    """{"version":"p_1","projects":[{"id":"p1","name":"Website","code":"WEB","client":"Globex","color":"#1565c0",
    "tasks":[{"id":"t1","title":"Homepage","mine":true}]}],"defaultProject":null}"""

const val ATTENDANCE =
    """{"asked":true,"day":"$TODAY","marked":false,"mark":null,
    "statuses":[{"value":"present","label":"Present"},{"value":"remote","label":"Working remotely"}],"place":true}"""

const val DAY =
    """{"day":{"day":"$TODAY","status":"short","targetMs":28800000,"activeMs":7200000,"workedMs":7200000,"idleMs":0},
    "sessions":[{"id":"s1","startedAt":1,"endedAt":2,"project":"Website","task":"Homepage","note":"","activeMs":3600000,"idleMs":0,"keys":0,"clicks":0}],
    "apps":[],"screenshots":[{"id":"sh1","takenAt":1,"screen":1,"blurred":false,"webcam":true,"activity":90,"deletableUntil":1790003000000}],
    "attendance":{"at":1,"status":"remote","label":"Working remotely","note":""}}"""

const val DAYS =
    """{"days":[{"day":"$TODAY","status":"short","targetMs":28800000,"activeMs":7200000,"workedMs":7200000,"idleMs":0,"activity":92,"name":null}],
    "total":{"targetMs":28800000,"workedMs":7200000,"missingMs":21600000,"activity":92}}"""

/** The 60 days before the end of [TODAY]: the overview's own question. */
const val RECENT = "GET /days?from=2026-07-24&to=2026-09-21"

const val PLACES =
    """{"day":"$TODAY","places":[{"id":"pl1","day":"$TODAY","at":1789990000000,"latitude":38.72,"longitude":-9.14,"accuracy":40,"kind":"attendance"},
    {"id":"pl2","day":"$TODAY","at":1789993600000,"latitude":38.73,"longitude":-9.15,"accuracy":12,"kind":"track"}]}"""

const val EARNINGS = """{"currency":"EUR","rate":20,"today":{"workedMs":3600000,"amount":20},"month":{"workedMs":36000000,"amount":200}}"""

const val MESSAGES = """{"messages":[{"id":"m1","at":5,"from":"manager","name":"Lee","text":"Hello"}],"unread":1}"""

const val CLAIMS =
    """{"claims":[{"id":"c1","day":"$TODAY","from":"14:30","minutes":45,"reason":"meeting","note":"Visit","status":"pending"}]}"""

