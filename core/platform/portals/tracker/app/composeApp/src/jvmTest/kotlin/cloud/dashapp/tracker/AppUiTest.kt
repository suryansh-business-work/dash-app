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

// Long, because the first test also loads Compose and Skia while the runner still builds the Android app.
@OptIn(ExperimentalTestApi::class)
private fun ComposeUiTest.waitForText(text: String) =
    waitUntil(timeoutMillis = 30_000) { onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty() }

@OptIn(ExperimentalTestApi::class)
private fun ComposeUiTest.waitForTag(tag: String) =
    waitUntil(timeoutMillis = 30_000) { onAllNodesWithTag(tag).fetchSemanticsNodes().isNotEmpty() }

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
                    on(RECENT, DAYS)
                    on("GET /locations", PLACES)
                    on("GET /screenshots/sh1?size=thumb", "not a picture")
                    on("POST /screenshots/sh1/delete", "{}")
                    on("POST /time-zone", "{}")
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
            platform.mayPlace = false
            tap("attendance:place")
            tap("attendance:submit")
            waitForTag("attendance:place:error")
            tap("attendance:place:settings")
            assertEquals(1, platform.settingsOpened)
            tap("attendance:place:without")
            waitForText("Before you start")
            tap("project:p1")
            tap("task:t1")
            tap("track:start")
            waitForText("Recording")
            waitForText("Everything is sent.")
            waitForTag("progress:ring")
            waitForTag("today:chart")
            waitForTag("tile:Earned today")
            tap("place:pl1:map")
            assertEquals("https://www.openstreetmap.org/?mlat=38.72&mlon=-9.14#map=16/38.72/-9.14", platform.opened.last())
            tap("track:pause")
            waitForText("Paused by you")
            tap("track:resume")
            tap("presence:lunch")
            waitForTag("track:resume")
            tap("track:resume")
            tap("track:stop")
            waitForTag("track:start")
            tap("notice:n1")

            tap("tab:Records")
            waitForTag("session:s1")
            waitForText("This picture cannot be shown.")
            tap("shot:sh1")
            tap("shot:sh1:delete")
            waitForText("No screenshots on this day.")
            tap("records:step:prev")
            waitForText("Sun 20 Sep")
            waitForText("Nothing to show yet.")
            tap("records:pick")
            tap("records:pick:grid:$TODAY")
            waitForTag("session:s1")

            tap("tab:Report")
            waitForTag("report:total")
            waitForTag("earnings")
            waitForTag("report:hours")
            tap("report:length:30")
            waitForText("Last 30 days")
            tap("report:share")
            assertEquals("time-2026-09.csv", platform.shared.single().first)
            tap("report:prev")
            waitForText("Aug 2026")
            tap("report:next")
            waitForTag("report:$TODAY")
            tap("report:grid:$TODAY")
            waitForTag("records:day")

            tap("tab:Messages")
            waitForTag("message:m1")
            tap("message:send")
            waitForTag("message:text:error")
            tap("messages:notices")
            waitForText("No notices yet.")
            tap("messages:away")
            tap("claim:from")
            tap("claim:from:ok")
            waitForText("12:00")
            tap("claim:project:p1")
            tap("claim:task:t1")
            tap("claim:submit")
            waitForTag("claim:reason:error")
            waitForTag("claim:c1:withdraw")
            tap("tab:Settings")
            waitForText("Ana Silva")
            waitForText("Recording pauses by itself after 15 minutes without use.")
            tap("permission:location:grant")
            waitForText("✓ Location")
            tap("settings:zone")
            onNodeWithTag("settings:zone:search").performTextInput("lisb")
            tap("settings:zone:Europe/Lisbon")
            waitUntil(timeoutMillis = 30_000) { portal.count("POST /time-zone") == 1 }
            tap("look:ocean")
            assertEquals("ocean", platform.store[SecureStore.LOOK])
            tap("progress:bar")
            assertEquals("bar", platform.store[SecureStore.PROGRESS])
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
