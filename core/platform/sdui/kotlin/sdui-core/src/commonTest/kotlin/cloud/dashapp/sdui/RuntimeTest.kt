package cloud.dashapp.sdui

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertTrue

private class FakeHost(
    var reply: (String, String, JsonElement?) -> Reply = { _, _, _ -> Reply(200, JsonObject(emptyMap())) },
    var agree: Boolean = true,
) : ActionHost {
    val log = mutableListOf<String>()
    val bodies = mutableListOf<JsonElement?>()

    override suspend fun call(
        method: String,
        url: String,
        body: JsonElement?,
    ): Reply {
        log += "$method $url"
        bodies += body
        return reply(method, url, body)
    }

    override fun navigate(route: String) {
        log += "navigate $route"
    }

    override fun back() {
        log += "back"
    }

    override fun reload() {
        log += "reload"
    }

    override fun toast(
        text: String,
        tone: String,
    ) {
        log += "toast $tone $text"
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

    override suspend fun confirm(
        title: String,
        text: String,
        confirmLabel: String,
    ): Boolean {
        log += "confirm $title"
        return agree
    }
}

@OptIn(ExperimentalCoroutinesApi::class)
class RuntimeTest {
    private val store =
        SignalStore(
            buildJsonObject {
                put("form.subject", "Login broken")
                put("form.priority", "high")
                put("n", 2)
                put("flag", true)
            },
        )

    @Test
    fun templatesReadSignalsAndTheEvent() {
        val template =
            SduiJson.parseToJsonElement(
                """{"subject":"${'$'}signal:form.subject","tags":["${'$'}signal:form.priority","x",3],
                "ticket":"${'$'}event.ticket.id","raw":"${'$'}event","missing":"${'$'}event.nope.deeper","n":1}""",
            )
        val event = buildJsonObject { putJsonObject("ticket") { put("id", "t9") } }
        val out = Templates.resolve(template, store, event) as JsonObject
        assertEquals(JsonPrimitive("Login broken"), out["subject"])
        assertEquals(JsonArray(listOf(JsonPrimitive("high"), JsonPrimitive("x"), JsonPrimitive(3))), out["tags"])
        assertEquals(JsonPrimitive("t9"), out["ticket"])
        assertEquals(event, out["raw"])
        assertEquals(JsonNull, out["missing"])
        assertEquals(JsonPrimitive(1), out["n"])
        assertEquals(listOf("form.subject", "form.priority"), Templates.signalsIn(template))
        assertEquals(emptyList(), Templates.signalsIn(null))
    }

    @Test
    fun conditionsCoverEveryOp() {
        fun c(json: String) = SduiJson.decodeFromString(Condition.serializer(), json)

        fun ok(json: String) = Conditions.evaluate(c(json), store)
        assertTrue(Conditions.evaluate(null, store))
        assertTrue(ok("""{"signal":"form.priority","op":"eq","value":"high"}"""))
        assertTrue(ok("""{"signal":"n","op":"eq","value":2.0}"""))
        assertFalse(ok("""{"signal":"n","op":"eq","value":"2"}"""))
        assertTrue(ok("""{"signal":"form.priority","op":"ne","value":"low"}"""))
        assertTrue(ok("""{"signal":"form.priority","op":"in","value":["low","high"]}"""))
        assertFalse(ok("""{"signal":"form.priority","op":"in","value":"high"}"""))
        assertTrue(ok("""{"signal":"missing","op":"empty"}"""))
        assertTrue(ok("""{"signal":"form.subject","op":"notEmpty"}"""))
        assertTrue(ok("""{"signal":"missing","op":"falsy"}"""))
        assertTrue(ok("""{"signal":"flag"}"""))
        assertTrue(ok("""{}"""))
        assertTrue(ok("""{"all":[{"signal":"flag"},{"signal":"n","op":"eq","value":2}]}"""))
        assertFalse(ok("""{"all":[{"signal":"flag"},{"signal":"missing"}]}"""))
        assertTrue(ok("""{"any":[{"signal":"missing"},{"signal":"flag"}]}"""))
        assertFalse(ok("""{"any":[{"signal":"missing"}]}"""))
        assertFalse(ok("""{"not":{"signal":"flag"}}"""))
        assertTrue(ok("""{"not":{"signal":"missing"},"signal":"flag"}"""))
        assertEquals(
            listOf("a", "b", "c", "d"),
            Conditions.signalsIn(c("""{"signal":"a","all":[{"signal":"b"}],"any":[{"signal":"c"}],"not":{"signal":"d"}}""")),
        )
        assertEquals(emptyList(), Conditions.signalsIn(null))
    }

    @Test
    fun simpleActionsReachTheHostStoreAndBus() =
        runTest(UnconfinedTestDispatcher()) {
            val host = FakeHost()
            val bus = SignalBus()
            val events = mutableListOf<SignalEvent>()
            val job = launch { bus.all.collect { events += it } }
            ActionRunner(store, bus, host).run(
                listOf(
                    Action.Navigate("project/1"),
                    Action.Back,
                    Action.Reload,
                    Action.Toast("Saved", Tone.SUCCESS),
                    Action.OpenUrl("https://pay.example/1"),
                    Action.SwitchOrg("globex"),
                    Action.Set("tab", JsonPrimitive("\$signal:form.priority")),
                    Action.Set("cleared"),
                    Action.Emit("ticket.sent", JsonPrimitive("\$event")),
                    Action.Emit("bare"),
                    Action.Unknown("future"),
                ),
                JsonPrimitive("evt"),
            )
            assertEquals(
                listOf("navigate project/1", "back", "reload", "toast success Saved", "open https://pay.example/1", "org globex"),
                host.log,
            )
            assertEquals(JsonPrimitive("high"), store["tab"])
            assertEquals(JsonNull, store["cleared"])
            assertEquals(listOf(SignalEvent("ticket.sent", JsonPrimitive("evt")), SignalEvent("bare")), events)
            job.cancel()
        }

    @Test
    fun anOpenUrlTakesTheUrlFromTheEvent() =
        runTest {
            val host = FakeHost()
            ActionRunner(store, SignalBus(), host).run(
                listOf(Action.OpenUrl("\$event.url")),
                buildJsonObject { put("url", "https://rzp.io/l/abc") },
            )
            assertEquals(listOf("open https://rzp.io/l/abc"), host.log)
        }

    @Test
    fun whatIsSharedMayComeFromTheEventAndNeedsAnAddress() =
        runTest {
            val host = FakeHost()
            val share = listOf(Action.Share("Green tea", "/shop/acme/p/tea"), Action.Share("\$signal:form.subject", "\$event.url"))
            ActionRunner(store, SignalBus(), host).run(share, buildJsonObject { put("url", "https://acme.in/x") })
            assertEquals(listOf("share Green tea /shop/acme/p/tea", "share Login broken https://acme.in/x"), host.log)
            ActionRunner(store, SignalBus(), host).run(share.drop(1))
            assertEquals(2, host.log.size)
        }

    @Test
    fun aRefusedConfirmationStopsTheRest() =
        runTest {
            val host = FakeHost(agree = false)
            ActionRunner(store, SignalBus(), host).run(listOf(Action.Confirm("Close ticket?", then = listOf(Action.Back)), Action.Reload))
            assertEquals(listOf("confirm Close ticket?"), host.log)
            host.agree = true
            host.log.clear()
            ActionRunner(store, SignalBus(), host).run(listOf(Action.Confirm("Close ticket?", then = listOf(Action.Back)), Action.Reload))
            assertEquals(listOf("confirm Close ticket?", "back", "reload"), host.log)
        }

    @Test
    fun aSuccessfulRequestSendsResolvedBodyKeepsTheAnswerAndRunsOnSuccess() =
        runTest(UnconfinedTestDispatcher()) {
            var busyDuring: JsonElement = JsonNull
            val host = FakeHost()
            val s = SignalStore(buildJsonObject { put("body", "Hello") })
            host.reply = { _, _, _ ->
                busyDuring = s["sending"]
                Reply(201, buildJsonObject { put("id", "m1") })
            }
            val request =
                Action.Request(
                    url = "/api/o/acme/client/tickets/t1/messages",
                    body = buildJsonObject { put("body", "\$signal:body") },
                    busy = "sending",
                    errors = "errs",
                    into = "last",
                    onSuccess = listOf(Action.Set("body", JsonPrimitive("")), Action.Emit("ticket.sent", JsonPrimitive("\$event.id"))),
                )
            val bus = SignalBus()
            val sent = async { bus.on("ticket.sent").take(1).toList() }
            ActionRunner(s, bus, host).run(listOf(request))
            assertEquals(JsonPrimitive(true), busyDuring)
            assertEquals(JsonPrimitive(false), s["sending"])
            assertEquals(listOf("POST /api/o/acme/client/tickets/t1/messages"), host.log)
            assertEquals(buildJsonObject { put("body", "Hello") }, host.bodies.single())
            assertEquals(JsonPrimitive(""), s["body"])
            assertEquals(buildJsonObject { put("id", "m1") }, s["last"])
            assertEquals(JsonObject(emptyMap()), s["errs"])
            assertEquals(JsonPrimitive("m1"), sent.await().single().payload)
        }

    @Test
    fun aBusyRequestIsNotSentTwice() =
        runTest {
            val host = FakeHost()
            val s = SignalStore(buildJsonObject { put("busy", true) })
            ActionRunner(s, SignalBus(), host).run(listOf(Action.Request(url = "/api/x", busy = "busy")))
            assertEquals(emptyList(), host.log)
        }

    @Test
    fun fieldErrorsLandInTheErrorsSignalAndTheMessageInAToast() =
        runTest {
            val host =
                FakeHost(reply = { _, _, _ ->
                    Reply(422, SduiJson.parseToJsonElement("""{"error":"Check the form.","fields":{"subject":"Required."}}"""))
                })
            val s = SignalStore()
            ActionRunner(s, SignalBus(), host).run(listOf(Action.Request(url = "/api/x", errors = "form.errors"), Action.Back))
            assertEquals(buildJsonObject { put("subject", "Required.") }, s["form.errors"])
            assertEquals(listOf("POST /api/x", "toast error Check the form.", "back"), host.log)
        }

    @Test
    fun onErrorReplacesTheToastAndOddBodiesFallBackToStatusText() =
        runTest {
            val host = FakeHost(reply = { _, _, _ -> Reply(403, JsonPrimitive("nope")) })
            ActionRunner(SignalStore(), SignalBus(), host).run(listOf(Action.Request(method = "GET", url = "/a")))
            assertEquals("toast error You do not have access to this.", host.log.last())
            host.reply = { _, _, _ -> Reply(500, buildJsonObject { put("fields", 3) }) }
            ActionRunner(SignalStore(), SignalBus(), host).run(listOf(Action.Request(url = "/b")))
            assertEquals("toast error Something went wrong. Try again.", host.log.last())
            host.reply = { _, _, _ -> Reply(409) }
            ActionRunner(SignalStore(), SignalBus(), host).run(listOf(Action.Request(url = "/c", onError = listOf(Action.Reload))))
            assertEquals("reload", host.log.last())
        }

    @Test
    fun networkFailuresBecomeAnOfflineMessageButCancellationPropagates() =
        runTest {
            val host = FakeHost(reply = { _, _, _ -> throw IllegalStateException("socket closed") })
            val s = SignalStore()
            ActionRunner(s, SignalBus(), host).run(listOf(Action.Request(url = "/a", busy = "b")))
            assertEquals("toast error You seem to be offline. Try again in a moment.", host.log.last())
            assertEquals(JsonPrimitive(false), s["b"])
            ActionRunner(s, SignalBus(), host) { "<${it.name}>" }.run(listOf(Action.Request(url = "/a")))
            assertEquals("toast error <Offline>", host.log.last())
            host.reply = { _, _, _ -> throw CancellationException("gone") }
            assertFailsWith<CancellationException> { ActionRunner(s, SignalBus(), host).run(listOf(Action.Request(url = "/a", busy = "b"))) }
            assertEquals(JsonPrimitive(false), s["b"])
        }

    @Test
    fun errorTextsCoverTheCommonStatuses() {
        listOf(0, 401, 403, 404, 409, 422, 500).forEach { assertTrue(ActionRunner.errorText(it).isNotBlank()) }
        assertEquals("Check the highlighted fields.", ActionRunner.errorText(422))
        assertEquals("Your sign-in has ended. Sign in again.", ActionRunner.errorText(401))
        assertEquals("This no longer exists.", ActionRunner.errorText(404))
        assertEquals("Someone changed this a moment ago. Reload and try again.", ActionRunner.errorText(409))
        assertEquals("You seem to be offline. Try again in a moment.", ActionRunner.errorText(0))
    }

    @Test
    fun theFeedStartsFromTheCurrentCursorEmitsLaterSignalsAndBacksOff() =
        runTest {
            val bus = SignalBus()
            val got = mutableListOf<String>()
            val listener = launch(UnconfinedTestDispatcher(testScheduler)) { bus.all.collect { got += it.name } }
            val cursors = mutableListOf<String?>()
            var calls = 0
            val feed =
                SignalFeed(bus, { cursor ->
                    cursors += cursor
                    calls++
                    when (calls) {
                        1 -> SignalBatch("10", listOf(ServerSignal("old.signal")))
                        2 -> throw IllegalStateException("offline")
                        3 -> throw IllegalStateException("offline")
                        4 -> SignalBatch("12", listOf(ServerSignal("ticket.message", JsonPrimitive("t1")), ServerSignal("invoice.paid")))
                        else -> SignalBatch("12")
                    }
                }, minBackoffMs = 1_000, maxBackoffMs = 1_500)
            val counts = feed.run().take(2).toList()
            assertEquals(listOf(2, 0), counts)
            assertEquals(listOf(null, "10", "10", "10", "12"), cursors)
            assertEquals(listOf("ticket.message", "invoice.paid"), got)
            assertEquals("12", feed.cursor)
            // Two failures waited 1 s and then 1.5 s (capped).
            assertEquals(2_500, testScheduler.currentTime)
            listener.cancel()
        }

    @Test
    fun theFeedStopsOnCancellation() =
        runTest {
            val feed = SignalFeed(SignalBus(), { throw CancellationException("stop") })
            assertFailsWith<CancellationException> { feed.run().toList() }
        }

    @Test
    fun replyProblemsAreLenient() {
        assertEquals(ApiProblem("x"), Reply(400, buildJsonObject { put("error", "x") }).problem)
        assertEquals(ApiProblem(), Reply(400, JsonPrimitive(1)).problem)
        assertTrue(Reply(204).ok)
        assertFalse(Reply(300).ok)
    }

    @Test
    fun navigateReadsTheRouteFromTheAnswerOrASignal() =
        runTest {
            val host = FakeHost(reply = { _, _, _ -> Reply(201, SduiJson.parseToJsonElement("""{"route":"ticket/7"}""")) })
            val store = SignalStore()
            store["tab"] = JsonPrimitive("projects")
            val runner = ActionRunner(store, SignalBus(), host)
            runner.run(
                listOf(
                    Action.Request(url = "/api/x", onSuccess = listOf(Action.Navigate("${'$'}event.route"))),
                    Action.Navigate("${'$'}signal:tab"),
                    Action.Navigate("support"),
                ),
            )
            assertEquals(listOf("POST /api/x", "navigate ticket/7", "navigate projects", "navigate support"), host.log)
        }
}
