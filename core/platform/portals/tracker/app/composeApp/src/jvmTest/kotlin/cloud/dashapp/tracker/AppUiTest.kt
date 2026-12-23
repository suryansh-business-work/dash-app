package cloud.dashapp.tracker

import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.v2.runComposeUiTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

@OptIn(ExperimentalTestApi::class)
private fun ComposeUiTest.waitForText(text: String) =
    waitUntil(timeoutMillis = 5_000) { onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty() }

@OptIn(ExperimentalTestApi::class)
private fun ComposeUiTest.waitForTag(tag: String) =
    waitUntil(timeoutMillis = 5_000) { onAllNodesWithTag(tag).fetchSemanticsNodes().isNotEmpty() }

@OptIn(ExperimentalTestApi::class)
private fun ComposeUiTest.tap(tag: String) {
    waitForTag(tag)
    // Nodes outside a scrolling page (the tab bar) cannot scroll and are already on screen.
    runCatching { onNodeWithTag(tag).performScrollTo() }
    onNodeWithTag(tag).performClick()
}

@OptIn(ExperimentalTestApi::class)
class AppUiTest {
    @Test
    fun aPersonSignsInAcceptsAndUsesEveryTab() =
        runComposeUiTest {
            val portal =
                FakePortal().apply {
                    on("POST /pair", """{"pairId":"p4","userCode":"BCDF-2345","verifyUrl":"https://x/login","pollSeconds":1}""", 201)
                    on("POST /token", """{"status":"connected","token":"dtk_abc","org":{"slug":"acme"}}""")
                    on("POST /heartbeat", beat(accepted = false))
                    on("GET /consent", CONSENT)
                    on("POST /consent", """{"accepted":true}""")
                    on("GET /projects", PROJECTS)
                    on("GET /attendance", ATTENDANCE)
                    on("POST /attendance", ATTENDANCE.replace(""""marked":false""", """"marked":true"""))
                    on("POST /presence", """{}""")
                    on("GET /day?day=$TODAY", DAY)
                    on("GET /days?from=2026-09-01&to=2026-09-30", DAYS)
                    on("GET /earnings", EARNINGS)
                    on("GET /messages", MESSAGES)
                    on("POST /messages/read", "{}")
                    on("GET /notices", """{"notices":[]}""")
                    on("GET /claims", CLAIMS)
                    on("POST /sign-out", "{}")
                }
            val platform = FakePlatform(portal.engine)
            setContent { App(platform, loop = false) }
            tap("signin:submit")
            waitForTag("consent:accept")
            assertEquals("dtk_abc", platform.store[SecureStore.TOKEN])
            waitForText("1 screenshot every 10 minutes.")
            waitForText("Key presses and taps: never")
            tap("consent:accept")
            waitForTag("consent:name:error")
            onNodeWithTag("consent:name").performTextInput("Ana Silva")
            portal.on("POST /heartbeat", beat())
            tap("consent:accept")
            waitForTag("track:start")

            tap("attendance:submit")
            waitForTag("attendance:status:error")
            tap("attendance:remote")
            tap("attendance:submit")
            tap("project:p1")
            tap("task:t1")
            tap("track:start")
            waitForText("Recording")
            tap("presence:lunch")
            waitForTag("track:resume")
            tap("track:resume")
            tap("track:stop")
            waitForTag("track:start")
            tap("notice:n1")

            tap("tab:Records")
            waitForTag("session:s1")
            waitForTag("shot:sh1")
            tap("tab:Report")
            waitForTag("report:total")
            waitForTag("earnings")
            tap("tab:Messages")
            waitForTag("message:m1")
            tap("message:send")
            waitForTag("message:text:error")
            tap("claim:submit")
            waitForTag("claim:reason:error")
            waitForTag("claim:c1:withdraw")
            tap("tab:Settings")
            waitForText("Ana Silva")
            tap("theme:Dark")
            assertEquals("Dark", platform.store[SecureStore.THEME])
            tap("settings:sound")
            assertEquals("off", platform.store[SecureStore.SOUND])
            tap("signout")
            waitForTag("signin:submit")
            assertNull(platform.store[SecureStore.TOKEN])
        }

    @Test
    fun anIphoneSaysWhatItCannotRecord() =
        runComposeUiTest {
            val portal =
                FakePortal().apply {
                    on("POST /heartbeat", beat(ok = false))
                    on("GET /projects", PROJECTS)
                    on("GET /attendance", """{"asked":false}""")
                }
            val platform =
                FakePlatform(portal.engine, MemoryStore(mapOf(SecureStore.TOKEN to "dtk_abc")), Capabilities(false, false, false))
            setContent { App(platform, loop = false) }
            waitForTag("track:start")
            tap("tab:Settings")
            waitForText("Screenshots: not on this phone")
            waitForText("Time worked, while the tracker is open")
        }
}
