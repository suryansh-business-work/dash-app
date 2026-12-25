package cloud.dashapp.mobile

import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.v2.runComposeUiTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/** The first start and the language of the app. */
@OptIn(ExperimentalTestApi::class)
class TourUiTest {
    private val portal = FakePortal()

    private fun platform(
        store: SecureStore,
        first: Boolean = true,
    ) = FakePlatform(Brand(Kind.Shop, "Fresh", org = "fresh"), store, portal.engine, first = first)

    private fun ComposeUiTest.shows(text: String) =
        waitUntil(timeoutMillis = 30_000) { onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty() }

    private fun ComposeUiTest.waits(tag: String) =
        waitUntil(timeoutMillis = 30_000) { onAllNodesWithTag(tag).fetchSemanticsNodes().isNotEmpty() }

    @Test
    fun theFirstStartShowsTheWayInTheChosenLanguage() =
        runComposeUiTest {
            val store = MemoryStore()
            setContent { App(platform(store)) }
            shows("Welcome to Fresh")
            onNodeWithTag("language:phone").assertIsSelected()
            onNodeWithTag("language:hi").performClick()
            shows("Fresh में आपका स्वागत है")
            onNodeWithTag("language:hi").assertIsSelected()
            onNodeWithTag("tour:next").performClick()
            shows("ऑर्डर")
            onNodeWithTag("tour:next").performClick()
            shows("ख़बर और मदद")
            onNodeWithTag("tour:next").performClick()
            waits("customer:send")
            shows("मुझे कोड भेजें")
            assertEquals("hi", store[SecureStore.LANGUAGE])
        }

    @Test
    fun theTourCanBeSkipped() =
        runComposeUiTest {
            val store = MemoryStore()
            setContent { App(platform(store)) }
            waits("tour:skip")
            onNodeWithTag("tour:skip").performClick()
            waits("customer:send")
            assertTrue(store[SecureStore.TOUR] != null)
        }

    @Test
    fun theLanguageChosenInTheSettingsIsSpokenAtOnceAndKeptAtTheAccount() =
        runComposeUiTest {
            val account = "PUT /api/public/customers/fresh/me/language"
            portal.on("GET /api/public/shop/fresh/me/screens/home", screen("home", "Hello Meera"))
            portal.on(account, """{"language":"hi"}""")
            val store = MemoryStore(mapOf(SecureStore.SESSION to KEY, SecureStore.ORG to "fresh"))
            setContent { App(platform(store, first = false)) }
            shows("Hello Meera")
            onNodeWithTag("account").performClick()
            onNodeWithTag("settings").performClick()
            waits("language:hi")
            onNodeWithTag("language:hi").performScrollTo().performClick()
            shows("सेटिंग")
            waitUntil(timeoutMillis = 30_000) { portal.log.count { it == account } == 1 }
            onNodeWithTag("back").performClick()
            shows("Hello Meera")
            assertEquals("hi", portal.last("GET /api/public/shop/fresh/me/screens/home").headers["Accept-Language"])
        }
}
