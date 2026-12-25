package cloud.dashapp.client

import androidx.compose.foundation.layout.width
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.v2.runComposeUiTest
import androidx.compose.ui.unit.dp
import cloud.dashapp.sdui.compose.DashTheme
import cloud.dashapp.sdui.compose.ThemeMode
import kotlinx.coroutines.CompletableDeferred
import kotlin.test.Test
import kotlin.test.assertEquals

@OptIn(ExperimentalTestApi::class)
private fun ComposeUiTest.waitForTag(tag: String) =
    waitUntil(timeoutMillis = 30_000) { onAllNodesWithTag(tag).fetchSemanticsNodes().isNotEmpty() }

@OptIn(ExperimentalTestApi::class)
private fun ComposeUiTest.waitForText(text: String) =
    waitUntil(timeoutMillis = 30_000) { onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty() }

@OptIn(ExperimentalTestApi::class)
class SignInUiTest {
    @Test
    fun theSplashShowsFirstThenTheSignInForm() =
        runComposeUiTest {
            val portal = FakePortal()
            val store = MemoryStore()
            mainClock.autoAdvance = false
            setContent { App(FakePlatform(store, portal.engine), splashMillis = 1200) }
            mainClock.advanceTimeByFrame()
            onNodeWithTag("splash").assertExists()
            onNodeWithText("dashapp.cloud").assertExists()
            mainClock.autoAdvance = true
            waitForTag("signin:submit")
            assertEquals(0, onAllNodesWithTag("splash").fetchSemanticsNodes().size)
        }

    @Test
    fun anEmailAndPasswordSignInOpensTheDashboard() =
        runComposeUiTest {
            val portal =
                FakePortal().apply {
                    on("GET /api/session", SESSION)
                    on("GET /api/o/acme/client/nav", NAV)
                    on("GET /api/o/acme/client/signals?wait=25", """{"cursor":"1","items":[]}""")
                    on(
                        "GET /api/o/acme/client/screens/dashboard",
                        """{"schema":1,"id":"d","root":{"type":"text","text":"Welcome to Acme"}}""",
                    )
                    on("POST /api/auth/token", """{"error":"Email or password is incorrect"}""", 401)
                }
            val store = MemoryStore()
            setContent { App(FakePlatform(store, portal.engine), splashMillis = 0) }
            waitForTag("signin:submit")
            onNodeWithTag("signin:submit").performClick()
            waitForText("Enter your email address.")

            onNodeWithTag("signin:email").performTextInput("asha@acme.com")
            onNodeWithTag("signin:email").performImeAction()
            onNodeWithTag("signin:password").performTextInput("wrong")
            onNodeWithTag("signin:show").performClick()
            onNodeWithText("wrong").assertExists() // shown in clear text
            onNodeWithTag("signin:show").performClick()
            onNodeWithTag("signin:password").performImeAction()
            waitForText("Email or password is incorrect")

            portal.on("POST /api/auth/token", """{"token":"jwt.ok","expiresAt":1}""")
            onNodeWithTag("signin:submit").performClick()
            waitForText("Welcome to Acme")
            assertEquals("jwt.ok", store[SecureStore.TOKEN])
        }

    @Test
    fun theFormWaitsWhileSigningIn() =
        runComposeUiTest {
            val answer = CompletableDeferred<String?>()
            var opened = 0
            setContent {
                CompositionLocalProvider(LocalReducedMotion provides true) {
                    DashTheme(ThemeMode.Light) {
                        SignInScreen(message = "Your sign-in has ended.", onPassword = { _, _ -> answer.await() }, onBrowser = { opened++ })
                    }
                }
            }
            onNodeWithTag("signin:message").assertExists()
            onNodeWithTag("signin:browser").performClick()
            assertEquals(1, opened)
            onNodeWithTag("signin:submit").performClick()
            onNodeWithTag("signin:submit").assertIsNotEnabled()
            onNodeWithTag("signin:browser").assertIsNotEnabled()
            answer.complete("Too many attempts.")
            waitForText("Too many attempts.")
        }

    @Test
    fun theLogoAnimatesAndDrawsInDarkMode() =
        runComposeUiTest {
            mainClock.autoAdvance = false
            setContent {
                DashTheme(ThemeMode.Dark) {
                    DashAppLogo(Modifier.width(94.dp))
                }
            }
            mainClock.advanceTimeBy(1_000)
            onNodeWithTag("logo").assertExists()
        }

    @Test
    fun theSplashAnimatesInLightMode() =
        runComposeUiTest {
            mainClock.autoAdvance = false
            setContent { DashTheme(ThemeMode.Light) { SplashScreen() } }
            mainClock.advanceTimeBy(500)
            onNodeWithTag("splash").assertExists()
        }
}
