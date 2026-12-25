package cloud.dashapp.sdui.compose

import cloud.dashapp.sdui.Action
import cloud.dashapp.sdui.Node
import cloud.dashapp.sdui.Reply
import cloud.dashapp.sdui.SduiJson
import cloud.dashapp.sdui.SignalBus
import cloud.dashapp.sdui.SignalEvent
import cloud.dashapp.sdui.SignalStore
import cloud.dashapp.sdui.Tone
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.ImageBitmapConfig
import androidx.compose.ui.graphics.colorspace.ColorSpaces
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** A server in memory: answers by "METHOD url" (or by url for GET), records every call. */
class FakeServer(
    val routes: MutableMap<String, (JsonElement?) -> Reply> = mutableMapOf(),
) : SduiClient {
    val calls = mutableListOf<String>()
    val bodies = mutableListOf<JsonElement?>()
    val pictures = mutableMapOf<String, () -> ByteArray?>()

    fun json(
        key: String,
        status: Int = 200,
        body: String,
    ) {
        routes[key] = { Reply(status, SduiJson.parseToJsonElement(body)) }
    }

    override suspend fun request(
        method: String,
        url: String,
        body: JsonElement?,
    ): Reply {
        calls += "$method $url"
        bodies += body
        val handler = routes["$method $url"] ?: routes[url].takeIf { method == "GET" } ?: error("no route $method $url")
        return handler(body)
    }

    override suspend fun picture(url: String): ByteArray? {
        calls += "PICTURE $url"
        return pictures[url]?.invoke()
    }
}

/** A picture of a size, without pixels. */
class FakePicture(
    override val width: Int,
    override val height: Int,
) : ImageBitmap {
    override val colorSpace = ColorSpaces.Srgb
    override val hasAlpha = false
    override val config = ImageBitmapConfig.Argb8888

    override fun readPixels(
        buffer: IntArray,
        startX: Int,
        startY: Int,
        width: Int,
        height: Int,
        bufferOffset: Int,
        stride: Int,
    ) = Unit

    override fun prepareToDraw() = Unit
}

class FakeEnv : ScreenEnvironment {
    val log = mutableListOf<String>()

    override fun navigate(route: String) {
        log += "navigate $route"
    }

    override fun back() {
        log += "back"
    }

    override fun openUrl(url: String) {
        log += "open $url"
    }

    override fun share(
        text: String,
        url: String,
    ) {
        log += "share $text $url"
    }

    override fun switchOrg(org: String) {
        log += "org $org"
    }

    override fun toast(
        text: String,
        tone: String,
    ) {
        log += "toast $tone $text"
    }
}

fun node(json: String): Node = SduiJson.decodeFromString(cloud.dashapp.sdui.NodeSerializer, json)

@OptIn(ExperimentalCoroutinesApi::class)
class LogicTest {
    @Test
    fun urlsEncodeAndSkipEmptyValues() {
        assertEquals("a%20b%26c%3D%E2%82%B9-_.~", Urls.encode("a b&c=₹-_.~"))
        assertEquals("/x?page=1&q=hi%21", Urls.withQuery("/x", listOf("page" to "1", "status" to "", "q" to "hi!")))
        assertEquals("/x?a=1&b=2", Urls.withQuery("/x?a=1", listOf("b" to "2")))
        assertEquals("/x", Urls.withQuery("/x", listOf("b" to "")))
    }

    @Test
    fun formatsFollowTheChartFormat() {
        assertEquals("1,234,568", Formats.value(1234567.8, "number"))
        assertEquals("₹59,000", Formats.value(59000.0, "currency", "INR"))
        assertEquals("USD 12", Formats.value(12.0, "currency", "USD"))
        assertEquals("₹5", Formats.value(5.0, "currency"))
        assertEquals("25%", Formats.value(0.25, "percent"))
        assertEquals("12.5%", Formats.value(0.125, "percent"))
        assertEquals("-1,000", Formats.grouped(-1000.0))
        assertEquals("2.5Cr", Formats.short(25_000_000.0))
        assertEquals("3L", Formats.short(300_000.0, "INR"))
        assertEquals("1.5M", Formats.short(1_500_000.0, "USD"))
        assertEquals("2K", Formats.short(2_000.0))
        assertEquals("950", Formats.short(950.0))
        assertEquals("-0.5", Formats.trim(-0.5))
    }

    @Test
    fun gridFitsColumnsAndKeepsOne() {
        assertEquals(3, gridColumns(660f, 200f, 12f))
        assertEquals(1, gridColumns(100f, 200f, 12f))
    }

    @Test
    fun palettesFollowTheModeAndTones() {
        assertEquals(DashPalette.Dark, paletteFor(ThemeMode.System, systemDark = true))
        assertEquals(DashPalette.Light, paletteFor(ThemeMode.System, systemDark = false))
        assertEquals(DashPalette.Dark, paletteFor(ThemeMode.Dark, systemDark = false))
        assertEquals(DashPalette.Light, paletteFor(ThemeMode.Light, systemDark = true))
        val p = DashPalette.Light
        assertEquals(p.success, p.tone(Tone.SUCCESS))
        assertEquals(p.error, p.tone(Tone.ERROR))
        assertEquals(p.warning, p.tone(Tone.WARNING))
        assertEquals(p.violet, p.tone(Tone.INFO))
        assertEquals(p.accentText, p.tone(Tone.ACCENT))
        assertEquals(p.textSecondary, p.tone(null))
        assertEquals(5, p.series.size)
    }

    @Test
    fun aSignatureIsAPicture() {
        val png = Ink.png(listOf(listOf(Offset(10f, 10f), Offset(90f, 40f)), listOf(Offset(50f, 25f))), 100, 50)
        assertEquals(listOf(0x89, 0x50, 0x4E, 0x47), png.take(4).map { it.toInt() and 0xFF })
        // 480 wide, so 240 high: 61 bytes a line, and the frame around them.
        assertEquals(480, png[18].toInt() and 0xFF shl 8 or (png[19].toInt() and 0xFF))
        assertEquals(240, png[23].toInt() and 0xFF)
        assertEquals(240 * 61 + 68, png.size)
        assertTrue(png.drop(48).count { it.toInt() != 0 && it.toInt() != -1 } > 100, "there is ink")
    }

    @Test
    fun aBrandColourStaysReadable() {
        assertNull(colorOf("blue"))
        assertNull(colorOf("#12345"))
        listOf("#1450C8", "#FFEE00", "#000000", "#FFFFFF").forEach { hex ->
            listOf(DashPalette.Light, DashPalette.Dark).forEach { plain ->
                val p = plain.branded(assertNotNull(colorOf(hex)))
                assertTrue(contrastOf(p.accent, p.page) >= 4.5f, "$hex on the page")
                assertTrue(contrastOf(p.accentText, p.page) >= 6f, "$hex as text")
                assertTrue(contrastOf(p.onButton, p.button) >= 4.5f, "text on a button of $hex")
                assertEquals(plain.text, p.text)
            }
        }
        assertEquals(colorOf("#1450C8"), DashPalette.Light.branded(assertNotNull(colorOf("#1450C8"))).accent)
    }

    @Test
    fun everyLookReadsWellInLightAndDark() {
        assertEquals(Look.entries.size, Look.entries.map { it.id }.toSet().size)
        val brand = assertNotNull(colorOf("#FFEE00"))
        listOf(DashPalette.Light, DashPalette.Dark).forEach { plain ->
            assertEquals(plain, plain.inLook(Look.Dash, brand))
            assertEquals(plain.branded(brand), plain.inLook(Look.Brand, brand))
            assertEquals(plain, plain.inLook(Look.Brand))
            Look.entries.forEach { look ->
                val p = plain.inLook(look, brand)
                val name = "${look.id}, dark ${p.dark}"
                assertTrue(contrastOf(p.accent, p.page) >= 4.5f, "$name on the page")
                assertTrue(contrastOf(p.accent, p.card) >= 4.5f, "$name on a card")
                assertTrue(contrastOf(p.accentText, p.card) >= 6f, "$name as text")
                assertTrue(contrastOf(p.onAccent, p.accent) >= 4.5f, "the tick on $name")
                assertTrue(contrastOf(p.onButton, p.button) >= 4.5f, "text on a button of $name")
                assertEquals(plain.text, p.text)
            }
        }
    }

    @Test
    fun chartSeriesAndSummary() {
        val n = node("""{"type":"chart","labels":["Jan","Feb"],"series":[{"label":"Won","data":[1000,2000]},{"label":"x"}],"format":"currency"}""")
        val s = chartSeries(n)
        assertEquals(listOf(Series("Won", listOf(1000.0, 2000.0)), Series("x", emptyList())), s)
        assertEquals("Won: Jan ₹1,000, Feb ₹2,000; x: Jan ₹0, Feb ₹0", chartSummary(listOf("Jan", "Feb"), s, "currency", "INR"))
        assertEquals(emptyList(), chartSeries(node("""{"type":"chart"}""")))
    }

    @Test
    fun selectOptionsAndSendAction() {
        assertEquals(listOf("a" to "A", "" to "All"), options(node("""{"type":"select","options":[{"value":"a","label":"A"},{"label":"All"}]}""")))
        assertEquals(emptyList(), options(node("""{"type":"select"}""")))
        val a = sendAction("/api/t/1/messages", "msg", "msg.busy")
        assertIs<Action.Request>(a)
        assertEquals("""{"body":"${'$'}signal:msg"}""", a.body.toString())
        assertEquals(listOf<Action>(Action.Set("msg", JsonPrimitive(""))), a.onSuccess)
    }

    private val listNode =
        node(
            """{"type":"list","id":"t","source":{"url":"/api/l","params":{"q":"${'$'}signal:q","status":"${'$'}signal:st","fixed":"x"}},
               "pageSize":2,"refreshOn":["ticket.*"],"search":{"bind":"q"},"filters":[{"bind":"st","options":[]},{"bind":""}]}""",
        )

    @Test
    fun listsPageAndReadTheirSignals() =
        runTest {
            val store = SignalStore(SduiJson.parseToJsonElement("""{"q":"logo","st":""}""").jsonObject)
            val server = FakeServer()
            server.json("/api/l?page=1&pageSize=2&q=logo&fixed=x", body = """{"items":[{"id":"1","title":"A"},{"id":"2","title":"B"}],"total":3,"page":1,"pageSize":2}""")
            server.json("/api/l?page=2&pageSize=2&q=logo&fixed=x", body = """{"items":[{"id":"3","title":"C"}],"total":3,"page":2,"pageSize":2}""")
            val l = ListLoader(listNode, store, server)
            assertEquals(listOf("q", "st"), l.watched)
            assertEquals(listOf("ticket.*"), l.refreshOn)
            l.load()
            assertEquals(listOf("1", "2"), l.view.value.items.map { it.id })
            assertTrue(l.view.value.hasMore)
            l.load(more = true)
            assertEquals(listOf("1", "2", "3"), l.view.value.items.map { it.id })
            assertFalse(l.view.value.hasMore)
            l.load()
            assertEquals(2, l.view.value.items.size, "a fresh load starts at the first page")
        }

    @Test
    fun aFailedListKeepsItsItemsAndSaysWhy() =
        runTest {
            val store = SignalStore()
            val server = FakeServer()
            server.json("/api/l?page=1&pageSize=2&fixed=x", body = """{"items":[{"id":"1","title":"A"}],"total":1}""")
            val l = ListLoader(listNode, store, server)
            l.load()
            server.json("/api/l?page=1&pageSize=2&fixed=x", status = 403, body = """{"error":"No access."}""")
            l.load()
            assertEquals("No access.", l.view.value.error)
            assertEquals(1, l.view.value.items.size)
            server.json("/api/l?page=1&pageSize=2&fixed=x", status = 500, body = "{}")
            l.load()
            assertEquals("This list could not be loaded.", l.view.value.error)
            server.json("/api/l?page=1&pageSize=2&fixed=x", body = """{"items":[{"title":"no id"}]}""")
            l.load()
            assertEquals("This list could not be read.", l.view.value.error)
            server.routes["/api/l?page=1&pageSize=2&fixed=x"] = { error("offline") }
            l.load()
            assertEquals("This list could not be loaded.", l.view.value.error)
            val bare = ListLoader(node("""{"type":"list"}"""), store, server)
            assertEquals("", bare.url)
            assertEquals(ListLoader.DEFAULT_PAGE_SIZE, bare.pageSize)
        }

    @Test
    fun chatsLoadAndKeepTheLastThreadOnFailure() =
        runTest {
            val server = FakeServer()
            val n = node("""{"type":"chat","source":{"url":"/api/m"},"refreshOn":["ticket.message"],"send":{"url":"/api/m","bind":"msg","busy":"msg.busy"}}""")
            val c = ChatLoader(n, server)
            assertEquals("msg", c.bind)
            assertEquals("msg.busy", c.busy)
            assertEquals("/api/m", c.sendUrl)
            server.json("/api/m", body = """{"messages":[{"id":"1","body":"Hi","authorName":"A","role":"client","at":"2026-12-01T10:00:00Z"}],"canSend":true}""")
            c.load()
            assertEquals("Hi", c.thread.value?.messages?.single()?.body)
            server.json("/api/m", status = 500, body = "{}")
            c.load()
            server.json("/api/m", body = """{"messages":[{"id":1}]}""")
            c.load()
            server.routes["/api/m"] = { error("offline") }
            c.load()
            assertEquals(1, c.thread.value?.messages?.size)
            assertNull(ChatLoader(node("""{"type":"chat"}"""), server).sendUrl)
        }

    @Test
    fun picturesStayInMemoryUpToTheirLimit() =
        runTest {
            val server = FakeServer()
            // One byte is one pixel here, which takes four: two pictures of 10 fit.
            val pictures = Pictures(server, limit = 80) { FakePicture(it.size, 1) }
            listOf("/api/a", "/api/b", "https://cdn.example/c").forEach { server.pictures[it] = { ByteArray(10) } }
            server.pictures["/api/big"] = { ByteArray(21) }
            val a = pictures.load("/api/a")
            pictures.load("/api/b")
            assertEquals(a, pictures.kept("/api/a"), "used again, so b is the oldest")
            pictures.load("https://cdn.example/c")
            assertNull(pictures.kept("/api/b"))
            assertNotNull(pictures.kept("/api/a"))
            assertNotNull(pictures.load("/api/big"), "shown, though too big to stay")
            assertNull(pictures.kept("/api/big"))
        }

    @Test
    fun aPictureThatDoesNotComeIsNone() =
        runTest {
            val server = FakeServer()
            val pictures = Pictures(server) { error("not a picture") }
            listOf("", "http://a.example/a.jpg", "tel:1", "/files/a", "data:image/png;base64,AA").forEach { assertNull(pictures.load(it), it) }
            assertEquals(emptyList(), server.calls, "never asked for")
            server.pictures["/api/text"] = { ByteArray(1) }
            server.pictures["/api/offline"] = { error("offline") }
            listOf("/api/text", "/api/offline", "/api/gone").forEach { assertNull(pictures.load(it), it) }
            assertNull(SduiClient { _, _, _ -> Reply(200) }.picture("/api/a"), "an app without pictures")
        }

    @OptIn(ExperimentalCoroutinesApi::class)
    @Test
    fun aPictureIsNoLongerFetchedOnceItLeavesTheScreen() =
        runTest {
            var stopped = false
            val slow =
                object : SduiClient by FakeServer() {
                    override suspend fun picture(url: String): ByteArray? =
                        try {
                            awaitCancellation()
                        } finally {
                            stopped = true
                        }
                }
            val fetching = launch { Pictures(slow).load("/api/a") }
            runCurrent()
            fetching.cancel()
            runCurrent()
            assertTrue(stopped && fetching.isCancelled)
        }

    private val screenJson =
        """{"schema":1,"id":"s","title":"S","state":{"tab":"a","n":1},"root":{"type":"text","text":"hi"},
           "on":{"ticket.*":[{"type":"set","signal":"seen","value":"${'$'}event.id"}],"*":[{"type":"set","signal":"any","value":true}]}}"""

    @Test
    fun screensLoadKeepTheirStateOnReloadAndRunHandlers() =
        runTest(UnconfinedTestDispatcher()) {
            val server = FakeServer()
            server.json("/api/s/dash", body = screenJson)
            server.json("/api/s/other", body = screenJson.replace("\"tab\":\"a\"", "\"tab\":\"z\",\"extra\":2"))
            val c = ScreenController(server, "/api/s/", SignalBus(), FakeEnv(), this)
            c.open("dash")
            val first = assertIs<ScreenState.Ready>(c.screen.value)
            first.store["tab"] = JsonPrimitive("b")
            c.reloadNow()
            val again = assertIs<ScreenState.Ready>(c.screen.value)
            assertTrue(again.store === first.store)
            assertEquals("b", again.store.text("tab"), "a reload keeps what the person chose")
            c.onSignal(SignalEvent("ticket.message", SduiJson.parseToJsonElement("""{"id":"7"}""")))
            assertEquals("7", again.store.text("seen"))
            assertEquals("true", again.store.text("any"))
            c.open("other")
            val other = assertIs<ScreenState.Ready>(c.screen.value)
            assertEquals("z", other.store.text("tab"))
            assertEquals("other", c.route)
        }

    @Test
    fun aReloadAddsNewStateSignals() =
        runTest(UnconfinedTestDispatcher()) {
            val server = FakeServer()
            server.json("/api/s/dash", body = screenJson)
            val c = ScreenController(server, "/api/s", SignalBus(), FakeEnv(), this)
            c.open("/dash")
            server.json("/api/s/dash", body = screenJson.replace("\"n\":1", "\"n\":1,\"fresh\":\"y\""))
            c.open("/dash")
            val r = assertIs<ScreenState.Ready>(c.screen.value)
            assertEquals("y", r.store.text("fresh"))
            server.json("/api/s/dash", status = 500, body = "{}")
            c.reloadNow()
            assertIs<ScreenState.Ready>(c.screen.value, "a failed reload keeps the page")
        }

    @Test
    fun screensFailClearly() =
        runTest(UnconfinedTestDispatcher()) {
            val server = FakeServer()
            val c = ScreenController(server, "/api/s", SignalBus(), FakeEnv(), this)
            server.json("/api/s/a", status = 404, body = "{}")
            c.open("a")
            assertEquals(ScreenState.Failed(404, "This no longer exists."), c.screen.value)
            server.json("/api/s/b", status = 403, body = """{"error":"Ask your admin."}""")
            c.open("b")
            assertEquals(ScreenState.Failed(403, "Ask your admin."), c.screen.value)
            server.json("/api/s/c", body = """{"nope":1}""")
            c.open("c")
            assertEquals(ScreenState.Failed(200, "This page could not be read."), c.screen.value)
            server.json("/api/s/d", body = """{"schema":99,"id":"d","root":{"type":"text"}}""")
            c.open("d")
            assertEquals(ScreenController.UPGRADE, (c.screen.value as ScreenState.Failed).status)
            server.routes["/api/s/e"] = { error("offline") }
            c.open("e")
            assertEquals(0, (c.screen.value as ScreenState.Failed).status)
            c.onSignal(SignalEvent("x"))
            c.run(listOf(Action.Back))
        }

    @Test
    fun actionsReachTheEnvironmentAndConfirmWaitsForAnAnswer() =
        runTest(UnconfinedTestDispatcher()) {
            val server = FakeServer()
            server.json("/api/s/a", body = screenJson)
            server.json("POST /api/do", body = """{"route":"ticket/9"}""")
            val env = FakeEnv()
            val c = ScreenController(server, "/api/s", SignalBus(), env, this)
            c.open("a")
            c.run(
                listOf(
                    Action.Request(url = "/api/do", onSuccess = listOf(Action.Navigate("${'$'}event.route"))),
                    Action.Back,
                    Action.OpenUrl("https://x"),
                    Action.Share("Green tea", "/p/tea"),
                    Action.SwitchOrg("beta"),
                    Action.Toast("Saved", Tone.SUCCESS),
                ),
            )
            assertEquals(listOf("navigate ticket/9", "back", "open https://x", "share Green tea /p/tea", "org beta", "toast success Saved"), env.log)
            c.run(emptyList())
            c.reload()
            val asked = async { c.confirm("Sure?", "", "Yes") }
            assertEquals("Sure?", c.confirming.value?.title)
            c.answer(true)
            assertTrue(asked.await())
            assertNull(c.confirming.value)
            val no = async { c.confirm("Again?", "t", "Yes") }
            c.answer(false)
            assertFalse(no.await())
        }
}
