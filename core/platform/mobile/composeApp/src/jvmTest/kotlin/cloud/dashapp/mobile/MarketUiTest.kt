package cloud.dashapp.mobile

import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.v2.runComposeUiTest
import androidx.compose.ui.unit.dp
import kotlin.test.Test
import kotlin.test.assertEquals

@OptIn(ExperimentalTestApi::class)
class MarketUiTest {
    @Test
    fun aGuestFindsARestaurantAndThenAnother() =
        runComposeUiTest {
            val portal =
                marketPortal().apply {
                    on("GET /api/public/dine-market?q=dosa&city=", """{"restaurants":[$DOSA]}""")
                    on("GET /api/public/dine/casa/me/screens/menu/b1", screen("menu", "Pizza and more"))
                    on("GET /api/public/dine/dosa/me/screens/menu/b2", screen("menu", "Dosa and more"))
                }
            setContent { App(FakePlatform(Kind.Food, MemoryStore(), portal.engine)) }
            waitForTag("restaurant:b1")
            onNodeWithTag("restaurant:b1").assertHeightIsAtLeast(48.dp)
            onNodeWithText("₹600 for two").assertExists()
            onNodeWithTag("restaurant:b1").performClick()
            waitForTag("customer:phone")
            assertEquals(0, onAllNodesWithTag("customer:org").fetchSemanticsNodes().size)
            onNodeWithTag("customer:other").performClick()
            waitForTag("restaurant:b1")
            onNodeWithTag("restaurant:b1").performClick()
            waitForTag("customer:phone")
            onNodeWithTag("customer:phone").performTextInput("9876543210")
            onNodeWithTag("customer:send").performClick()
            waitForTag("customer:code")
            onNodeWithTag("customer:code").performTextInput("123456")
            onNodeWithTag("customer:verify").performClick()
            waitForText("Pizza and more")

            onNodeWithTag("account").performClick()
            onNodeWithTag("restaurants").performClick()
            waitForTag("market:query")
            onNodeWithTag("market:query").performTextInput("dosa")
            waitUntil(timeoutMillis = 30_000) { onAllNodesWithTag("restaurant:b1").fetchSemanticsNodes().isEmpty() }
            onNodeWithTag("restaurant:b2").performClick()
            waitForText("Dosa and more")

            onNodeWithTag("account").performClick()
            onNodeWithTag("restaurants").performClick()
            waitForTag("back")
            onNodeWithTag("back").performClick()
            waitForText("Dosa and more")
        }

    @Test
    fun aListThatDoesNotComeCanBeTriedAgainAndACodeStillOpensABusiness() =
        runComposeUiTest {
            val portal = marketPortal().apply { offline = true }
            setContent { App(FakePlatform(Kind.Food, MemoryStore(), portal.engine)) }
            waitForTag("market:problem")
            portal.offline = false
            portal.on(MARKET, """{"restaurants":[]}""")
            onNodeWithTag("market:again").performClick()
            waitForTag("market:none")
            onNodeWithTag("market:code").performClick()
            waitForTag("customer:org")
        }
}
