package cloud.dashapp.sdui.compose

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.v2.runComposeUiTest
import androidx.compose.ui.unit.height
import androidx.compose.ui.unit.width
import cloud.dashapp.sdui.SignalBus
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

@OptIn(ExperimentalTestApi::class)
private fun ComposeUiTest.waitForText(text: String) =
    waitUntil(timeoutMillis = 30_000) { onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty() }

@OptIn(ExperimentalTestApi::class)
private fun ComposeUiTest.waitForTag(tag: String) =
    waitUntil(timeoutMillis = 30_000) { onAllNodesWithTag(tag).fetchSemanticsNodes().isNotEmpty() }

private const val S = "\$signal:"

private val dashboard =
    """
    {"schema":1,"id":"dash","title":"Dashboard","state":{"tab":"overview","form.subject":"","form.busy":false,"form.errors":{},"pick":"a"},
     "root":{"type":"column","children":[
       {"type":"text","text":"Welcome back, Asha","style":"title"},
       {"type":"text","text":"At a glance","style":"caption"},
       {"type":"banner","text":"One invoice is overdue.","tone":"warning"},
       {"type":"grid","min":200,"children":[
         {"type":"kpi","label":"Open tickets","value":"3","hint":"With the team","tone":"warning","onClick":[{"type":"navigate","route":"support"}]},
         {"type":"kpi","label":"Outstanding","value":"₹59,000"}]},
       {"type":"row","wrap":true,"children":[{"type":"badge","text":"Paid","tone":"success"},{"type":"link","text":"All projects","onClick":[{"type":"navigate","route":"projects"}]}]},
       {"type":"row","children":[{"type":"text","text":"grow","grow":true},{"type":"divider"}]},
       {"type":"tabs","bind":"tab","tabs":[{"id":"overview","label":"Overview"},{"id":"more","label":"More"}]},
       {"type":"section","title":"Overview","visibleWhen":{"signal":"tab","op":"eq","value":"overview"},
        "actions":[{"type":"button","label":"New","variant":"secondary","onClick":[{"type":"toast","text":"hi"}]}],
        "children":[
         {"type":"progress","value":0.5,"label":"50% complete"},
         {"type":"keyValue","items":[{"label":"Status","value":"In progress"}]},
         {"type":"chart","kind":"bar","labels":["Jan","Feb"],"series":[{"label":"Won","data":[1000,2000]},{"label":"Lost","data":[5,0]}],"format":"currency","currency":"INR"},
         {"type":"chart","kind":"line","labels":["Jan","Feb"],"series":[{"label":"Leads","data":[1,3]}],"format":"number"},
         {"type":"funnel","steps":[{"label":"New","value":10,"note":null},{"label":"Won","value":2,"note":"20%"}]},
         {"type":"timeline","items":[{"title":"Design","subtitle":"Done","done":true},{"title":"Build","tone":"info","actionLabel":"Mark done","onClick":[{"type":"toast","text":"marked","tone":"success"}]}]},
         {"type":"empty","title":"No updates yet","text":"The team posts them here."},
         {"type":"somethingNew","text":"skipped"}]},
       {"type":"card","title":"More card","visibleWhen":{"signal":"tab","op":"eq","value":"more"},"children":[{"type":"text","text":"Hidden until More"}]},
       {"type":"card","title":"Ask","children":[
         {"type":"textField","bind":"form.subject","label":"Subject","errors":"form.errors","field":"subject"},
         {"type":"textField","bind":"form.amount","label":"Amount","errors":"form.errors","field":"amount","inputType":"number","multiline":true},
         {"type":"select","bind":"pick","label":"Priority","options":[{"value":"a","label":"Normal"},{"value":"b","label":"High"}],"errors":"form.errors","field":"pick"},
         {"type":"button","label":"Send","variant":"primary","busy":"form.busy","enabledWhen":{"signal":"form.subject","op":"notEmpty"},
          "onClick":[{"type":"request","method":"POST","url":"/api/tickets","body":{"subject":"${S}form.subject","priority":"${S}pick"},
                      "busy":"form.busy","errors":"form.errors","onSuccess":[{"type":"toast","text":"Opened","tone":"success"},{"type":"navigate","route":"${'$'}event.route"}]}]},
         {"type":"button","label":"Delete","variant":"danger","onClick":[{"type":"confirm","title":"Delete it?","confirmLabel":"Yes, delete","then":[{"type":"toast","text":"deleted"}]}]},
         {"type":"button","label":"Plain","variant":"text"}]}
     ]}}
    """.trimIndent()

@OptIn(ExperimentalTestApi::class)
class ScreenHostTest {
    private fun ComposeUiTest.show(
        server: FakeServer,
        env: FakeEnv,
        route: String = "dash",
        bus: SignalBus = SignalBus(),
        mode: ThemeMode = ThemeMode.Light,
        unknown: MutableList<String> = mutableListOf(),
    ) {
        setContent {
            DashTheme(mode) {
                ScreenHost(route, "/api/screens", server, bus, env, onUnknown = { unknown += it })
            }
        }
    }

    @Test
    fun rendersTheComponentsAndFollowsSignals() =
        runComposeUiTest {
            val server = FakeServer()
            server.json("/api/screens/dash", body = dashboard)
            val env = FakeEnv()
            val unknown = mutableListOf<String>()
            show(server, env, unknown = unknown)
            waitForText("Welcome back, Asha")
            onNodeWithText("One invoice is overdue.").assertExists()
            onNodeWithText("₹59,000").assertExists()
            onNodeWithText("50% complete").assertExists()
            onNodeWithText("In progress").assertExists()
            onNodeWithText("20%", substring = true).assertExists()
            onNodeWithText("No updates yet").assertExists()
            onNodeWithText("Hidden until More").assertDoesNotExist()
            assertEquals(listOf("somethingNew"), unknown)

            onNodeWithTag("tab:more").performScrollTo().performClick()
            waitForText("Hidden until More")
            onNodeWithText("No updates yet").assertDoesNotExist()

            onNodeWithTag("kpi:Open tickets").performScrollTo().performClick()
            onNodeWithText("All projects").performClick()
            waitUntil(timeoutMillis = 30_000) { env.log.size == 2 }
            assertEquals(listOf("navigate support", "navigate projects"), env.log)
        }

    @Test
    fun aFormSendsItsSignalsShowsErrorsAndNavigatesToTheAnswer() =
        runComposeUiTest {
            val server = FakeServer()
            server.json("/api/screens/dash", body = dashboard)
            var attempt = 0
            server.routes["POST /api/tickets"] = {
                attempt++
                if (attempt == 1) {
                    cloud.dashapp.sdui.Reply(422, cloud.dashapp.sdui.SduiJson.parseToJsonElement("""{"error":"Check","fields":{"subject":"Too short."}}"""))
                } else {
                    cloud.dashapp.sdui.Reply(201, cloud.dashapp.sdui.SduiJson.parseToJsonElement("""{"route":"ticket/7"}"""))
                }
            }
            val env = FakeEnv()
            show(server, env)
            waitForTag("button:Send")
            onNodeWithTag("button:Send").assertIsNotEnabled()
            onNodeWithTag("field:form.subject").performScrollTo().performTextInput("Hi")
            onNodeWithTag("button:Send").assertIsEnabled()
            onNodeWithTag("select:pick").performScrollTo().performClick()
            onNodeWithText("High").performClick()
            onNodeWithTag("button:Send").performScrollTo().performClick()
            waitForText("Too short.")
            val body = server.bodies.last()!!.jsonObject
            assertEquals("Hi", body["subject"]!!.jsonPrimitive.content)
            assertEquals("b", body["priority"]!!.jsonPrimitive.content)
            onNodeWithTag("field:form.amount").performScrollTo().performTextInput("12")
            onNodeWithTag("button:Send").performScrollTo().performClick()
            waitUntil(timeoutMillis = 30_000) { env.log.contains("navigate ticket/7") }
            assertTrue(env.log.contains("toast success Opened"))
        }

    @Test
    fun confirmAsksBeforeRunning() =
        runComposeUiTest {
            val server = FakeServer()
            server.json("/api/screens/dash", body = dashboard)
            val env = FakeEnv()
            show(server, env, mode = ThemeMode.Dark)
            waitForTag("button:Delete")
            onNodeWithTag("button:Delete").performScrollTo().performClick()
            waitForText("Delete it?")
            onNodeWithText("Cancel").performClick()
            onNodeWithTag("button:Delete").performScrollTo().performClick()
            waitForText("Delete it?")
            onNodeWithText("Yes, delete").performClick()
            waitUntil(timeoutMillis = 30_000) { env.log.isNotEmpty() }
            assertEquals(listOf("toast neutral deleted"), env.log)
            onNodeWithText("Mark done").performScrollTo().performClick()
            onNodeWithTag("button:New").performScrollTo().performClick()
            waitUntil(timeoutMillis = 30_000) { env.log.size == 3 }
        }

    @Test
    fun listsSearchPageAndRefreshOnSignals() =
        runComposeUiTest {
            val server = FakeServer()
            server.json(
                "/api/screens/support",
                body =
                    """{"schema":1,"id":"support","state":{"q":"","st":""},"root":{"type":"list","id":"tickets","source":{"url":"/api/lists/tickets","params":{"q":"${S}q","status":"${S}st"}},
                    "pageSize":1,"empty":"No tickets yet.","refreshOn":["ticket.*"],"search":{"bind":"q","placeholder":"Search tickets"},
                    "filters":[{"bind":"st","label":"Status","options":[{"value":"","label":"All"},{"value":"open","label":"Open"}]}]}}""",
            )
            server.json(
                "/api/lists/tickets?page=1&pageSize=1",
                body = """{"items":[{"id":"t1","title":"Logo size","subtitle":"T-0001","meta":["High","today"],"badge":{"text":"In queue","tone":"info"},"progress":0.3,"trailing":"₹10","onClick":[{"type":"navigate","route":"ticket/t1"}]}],"total":2,"page":1,"pageSize":1}""",
            )
            server.json("/api/lists/tickets?page=2&pageSize=1", body = """{"items":[{"id":"t2","title":"Invoice copy","image":"/api/files/paper"}],"total":2,"page":2,"pageSize":1}""")
            server.json("/api/lists/tickets?page=1&pageSize=1&q=zzz", body = """{"items":[],"total":0}""")
            server.json("/api/lists/tickets?page=1&pageSize=1&status=open", body = """{"items":[{"id":"t3","title":"Only open"}],"total":1}""")
            val env = FakeEnv()
            val bus = SignalBus()
            show(server, env, route = "support", bus = bus)
            waitForText("Logo size")
            onNodeWithText("High · today").assertExists()
            onNodeWithText("Load more").performClick()
            waitForText("Invoice copy")
            onAllNodesWithTag("thumb:/api/files/paper", useUnmergedTree = true).assertCountEquals(1)
            onNodeWithTag("item:t1").performScrollTo().performClick()
            waitUntil(timeoutMillis = 30_000) { env.log == listOf("navigate ticket/t1") }

            val before = server.calls.size
            bus.emit("ticket.created")
            waitUntil(timeoutMillis = 30_000) { server.calls.size > before }

            onNodeWithTag("filter:st").performScrollTo().performClick()
            onNodeWithText("Open").performClick()
            waitForText("Only open")
            onNodeWithTag("filter:st").performScrollTo().performClick()
            onNodeWithText("All").performClick()
            onNodeWithTag("search:q").performTextInput("zzz")
            waitForText("No tickets yet.")
        }

    @Test
    fun aScreenLoadsItselfAgainAsOftenAsItSays() =
        runComposeUiTest {
            val server = FakeServer()
            var n = 0
            server.routes["/api/screens/order"] = {
                n++
                if (n == 2) {
                    cloud.dashapp.sdui.Reply(500)
                } else {
                    cloud.dashapp.sdui.Reply(
                        200,
                        cloud.dashapp.sdui.SduiJson
                            .parseToJsonElement("""{"schema":1,"id":"o","refresh":15,"root":{"type":"text","text":"Version $n"}}"""),
                    )
                }
            }
            show(server, FakeEnv(), route = "order")
            waitForText("Version 1")
            // One that fails changes nothing; the next one brings the news.
            mainClock.advanceTimeBy(15_100)
            waitUntil(timeoutMillis = 30_000) { n == 2 }
            onNodeWithText("Version 1").assertExists()
            mainClock.advanceTimeBy(15_100)
            waitForText("Version 3")
        }

    @Test
    fun aChatSendsAndReloads() =
        runComposeUiTest {
            val server = FakeServer()
            server.json(
                "/api/screens/ticket/1",
                body =
                    """{"schema":1,"id":"t","state":{"msg":"","msg.busy":false},"root":{"type":"chat","source":{"url":"/api/t/1/messages"},
                    "refreshOn":["ticket.message"],"send":{"url":"/api/t/1/messages","bind":"msg","busy":"msg.busy"}}}""",
            )
            val thread =
                mutableListOf(
                    """{"id":"1","body":"Hello","authorName":"Asha","role":"client","mine":true,"at":"2026-12-01T10:00:00Z"}""",
                    """{"id":"2","body":"Hi Asha","authorName":"Ravi","role":"team","at":"2026-12-01T10:05:00Z"}""",
                )
            server.routes["/api/t/1/messages"] = {
                cloud.dashapp.sdui.Reply(200, cloud.dashapp.sdui.SduiJson.parseToJsonElement("""{"messages":[${thread.joinToString(",")}],"canSend":true}"""))
            }
            server.routes["POST /api/t/1/messages"] = {
                thread += """{"id":"3","body":"Thanks","authorName":"Asha","role":"client","mine":true,"at":"2026-12-01T10:06:00Z"}"""
                cloud.dashapp.sdui.Reply(201)
            }
            show(server, FakeEnv(), route = "ticket/1")
            waitForText("Hi Asha")
            onNodeWithText("Ravi · DashApp team").assertExists()
            onNodeWithTag("chat:send").assertIsNotEnabled()
            onNodeWithTag("field:msg").performTextInput("Thanks")
            onNodeWithTag("chat:send").performScrollTo().performClick()
            waitUntil(timeoutMillis = 30_000) { onAllNodesWithText("Thanks").fetchSemanticsNodes().size == 1 && server.calls.count { it == "GET /api/t/1/messages" } >= 2 }
            assertEquals("""{"body":"Thanks"}""", server.bodies.last { it != null }.toString())
        }

    @Test
    fun picturesAndCodesSayWhatTheyShow() =
        runComposeUiTest {
            val server = FakeServer()
            server.json(
                "/api/screens/p",
                body =
                    """{"schema":1,"id":"p","root":{"type":"column","children":[
                    {"type":"image","url":"/api/files/door","alt":"The front door","ratio":2,"fit":"contain"},
                    {"type":"image","url":"/api/files/gone","alt":"The back door"},
                    {"type":"qr","text":"https://a.example/t/1","label":"Scan to follow"},
                    {"type":"qr","text":"${"a".repeat(400)}","label":"Too long"}]}}""",
            )
            server.pictures["/api/files/door"] = { Ink.png(listOf(listOf(Offset(1f, 1f))), 20, 10) }
            show(server, FakeEnv(), route = "p", mode = ThemeMode.Dark)
            waitForText("The back door") // in the place of the picture that did not come
            onNodeWithContentDescription("The front door").assertExists()
            onNodeWithText("The front door").assertDoesNotExist()
            val frame = onNodeWithTag("image:/api/files/door").getUnclippedBoundsInRoot()
            assertEquals(2f, frame.width / frame.height, 0.05f)
            onNodeWithText("Scan to follow").assertExists()
            onAllNodesWithTag("qr", useUnmergedTree = true).assertCountEquals(1)
            waitForText("a".repeat(400))
        }

    @Test
    fun aFailedScreenOffersToTryAgain() =
        runComposeUiTest {
            val server = FakeServer()
            server.json("/api/screens/x", status = 403, body = """{"error":"You do not have access to this."}""")
            show(server, FakeEnv(), route = "x", mode = ThemeMode.System)
            waitForText("You do not have access to this.")
            server.json("/api/screens/x", body = """{"schema":1,"id":"x","root":{"type":"text","text":"Now it works"}}""")
            onNodeWithText("Try again").performClick()
            waitForText("Now it works")
        }
}
