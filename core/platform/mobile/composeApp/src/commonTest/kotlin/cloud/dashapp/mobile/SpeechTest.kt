package cloud.dashapp.mobile

import cloud.dashapp.sdui.Phrase
import cloud.dashapp.sdui.compose.Look
import cloud.dashapp.sdui.compose.ThemeMode
import io.ktor.http.HttpHeaders
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.yield
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

private const val ACCOUNT = "/api/public/customers/fresh/me/language"

class WordsTest {
    private val hindi = Words.of(Language.Hindi)

    @Test
    fun everyWordIsThereInBothLanguagesWithTheSamePlaces() {
        val places = { text: String -> Regex("\\{\\d\\}").findAll(text).map { it.value }.toSet() }
        val script = 'ऀ'..'ॿ'
        for (w in Word.entries) {
            assertTrue(w.en.isNotBlank() && w.en.none { it in script }, w.name)
            assertTrue(w.hi.any { it in script }, w.name)
            assertEquals(places(w.en), places(w.hi), w.name)
        }
    }

    @Test
    fun theRendererSpeaksTheLanguageOfTheApp() {
        for (p in Phrase.entries) {
            assertEquals(p.text, Word.of(p)?.en, p.name)
            assertEquals(p.text, Words.English.phrases(p))
            assertEquals(Word.of(p)?.hi, hindi.phrases(p))
        }
    }

    @Test
    fun placesAreFilledInAndNothingInTheTextFilledInIsReadAsAPlace() {
        assertEquals("a@b.in cannot open Acme yet. Ask your manager to give you access.", Words.English(Word.NoAccount, "a@b.in", "Acme"))
        assertEquals("मैसेज, 3 नए", hindi(Word.NewMessages, 3))
        assertEquals("Welcome to {1}", Words.English(Word.TourWelcome, "{1}"))
        assertEquals("Version ", Words.English(Word.Version))
    }

    @Test
    fun aPhoneThatSpeaksNeitherGetsEnglish() {
        assertEquals(Language.Hindi, Language.of("hi-IN"))
        assertEquals(Language.Hindi, Language.of("HI_in"))
        listOf("en-IN", "ta-IN", "hil-PH", "").forEach { assertEquals(Language.English, Language.of(it), it) }
        assertNull(Language.named("hi-IN"))
    }

    @Test
    fun themesHaveNamesInBothLanguages() {
        assertEquals(listOf("System", "Light", "Dark"), ThemeMode.entries.map { Word.of(it).en })
        assertEquals(listOf(Look.Dash), Look.entries.filter { Word.of(it) == null })
        for (l in Look.entries.filter { it != Look.Brand && it != Look.Dash }) assertEquals(l.label, Word.of(l)?.en)
    }
}

class SpeechTest {
    private val portal = FakePortal()

    private fun platform(
        store: SecureStore,
        phone: String,
        kind: Kind = Kind.Shop,
    ) = FakePlatform(Brand(kind, "Acme", org = "fresh"), store, portal.engine, phone)

    @Test
    fun theAppFollowsThePhoneUntilSomebodyChooses() =
        runTest {
            val store = MemoryStore()
            val m = AppModel(platform(store, "hi-IN"))
            assertEquals("Acme का रंग", m.nameOf(Look.Brand))
            m.customer.requestCode("", " ")
            assertEquals("अपना फ़ोन नंबर या ईमेल लिखें।", (m.customer.step.value as CustomerStep.Phone).problem)
            m.api.request("GET", "/api/x", null)
            m.speech.choose(Language.English)
            m.api.request("GET", "/api/x", null)
            m.api.file("/api/x.pdf")
            assertEquals(listOf("hi-IN", "en", "en"), portal.seen.map { it.headers[HttpHeaders.AcceptLanguage] })
            assertEquals("Acme's colour", m.nameOf(Look.Brand))

            // The next start knows it; the phone's language can be chosen again.
            val next = AppModel(platform(store, "hi-IN"))
            assertEquals(Language.English, next.speech.chosen)
            next.speech.choose(null)
            assertEquals("hi-IN", next.speech.tag)
            assertEquals(Speech.PHONE, next.speech.decision.value)
        }

    @Test
    fun aLanguageTheAppDoesNotSpeakIsStillToldToTheServers() {
        val speech = Speech(MemoryStore()) { "ta-IN" }
        assertEquals("ta-IN", speech.tag)
        assertEquals(Words.English, speech.words)
    }

    @Test
    fun aPersonOfTheStaffReadsProblemsInTheirLanguage() =
        runTest {
            val m = AppModel(platform(MemoryStore(), "hi-IN", Kind.Rider))
            assertEquals("अपना ईमेल पता लिखें।", m.signInWithPassword("", ""))
            portal.offline = true
            assertEquals("DashApp से संपर्क नहीं हो पाया। अपना इंटरनेट देखें और फिर से कोशिश करें।", m.signInWithPassword("ravi@fresh.in", "pw"))
        }

    @Test
    fun aChoiceIsToldToTheAccountOnceAndAgainAfterANewSignIn() =
        runTest {
            val store = MemoryStore()
            val m = AppModel(platform(store, "en-IN"))
            m.speech.choose(Language.Hindi)
            portal.offline = true
            m.speech.settle(m.api, "fresh")
            portal.offline = false
            m.speech.settle(m.api, "fresh") // an older server without it
            portal.on("PUT $ACCOUNT", """{"language":"hi"}""")
            repeat(2) { m.speech.settle(m.api, "fresh") }
            assertEquals(3, portal.log.count { it == "PUT $ACCOUNT" })
            assertEquals("""{"language":"hi"}""", portal.bodyOf(portal.seen.lastIndex))

            m.speech.choose(null)
            m.speech.settle(m.api, "fresh")
            assertEquals("""{"language":""}""", portal.bodyOf(portal.seen.lastIndex))

            m.signOut()
            m.speech.settle(m.api, "fresh")
            assertEquals(5, portal.log.count { it == "PUT $ACCOUNT" })
        }

    @Test
    fun aNewPhoneTakesTheLanguageOfTheAccount() =
        runTest {
            val m = AppModel(platform(MemoryStore(), "en-IN"))
            for (answer in listOf("""{"language":""}""", """{"language":"xx"}""", "[]")) {
                portal.on("GET $ACCOUNT", answer)
                m.speech.settle(m.api, "fresh")
                assertNull(m.speech.decision.value)
            }
            portal.on("GET $ACCOUNT", """{"language":"hi"}""")
            m.speech.settle(m.api, "fresh")
            assertEquals(Language.Hindi, m.speech.chosen)
            val asked = portal.log.size
            m.speech.settle(m.api, "fresh")
            assertEquals(asked, portal.log.size)
        }

    @Test
    fun settlingCanBeStopped() =
        runTest {
            val never = CompletableDeferred<Unit>()
            val client =
                object : cloud.dashapp.sdui.compose.SduiClient by AppModel(platform(MemoryStore(), "en")).api {
                    override suspend fun request(
                        method: String,
                        url: String,
                        body: kotlinx.serialization.json.JsonElement?,
                    ): cloud.dashapp.sdui.Reply {
                        never.await()
                        return cloud.dashapp.sdui.Reply(200)
                    }
                }
            val job = launch { Speech(MemoryStore()) { "en" }.settle(client, "fresh") }
            yield()
            job.cancel()
            job.join()
            assertTrue(job.isCancelled)
        }
}

class ShareTest {
    @Test
    fun aPageIsSharedWithItsFullAddress() {
        val platform = FakePlatform(Kind.Shop, MemoryStore(), FakePortal().engine)
        val m = AppModel(platform)
        m.share("Green tea", "/shop/acme/p/tea")
        m.share("Acme", "https://acme.in")
        m.share("Odd", "http://acme.in")
        assertEquals(listOf("share Green tea https://ecomm.dashapp.cloud/shop/acme/p/tea", "share Acme https://acme.in"), platform.opened)
    }
}

class TourTest {
    private fun tour(store: SecureStore) = Tour(store, known = false)

    @Test
    fun theTourIsShownOnce() {
        val store = MemoryStore()
        assertTrue(tour(store).showing.value)
        // Closed in the middle, it starts again; read or skipped, it does not.
        val second = tour(store)
        assertTrue(second.showing.value)
        second.over()
        assertFalse(second.showing.value)
        assertFalse(tour(store).showing.value)
    }

    @Test
    fun whoUsedTheAppBeforeNeverSeesIt() =
        runTest {
            for ((kind, key) in listOf(Kind.Shop to SecureStore.SESSION, Kind.Rider to SecureStore.TOKEN)) {
                val store = MemoryStore(mapOf(key to KEY))
                val m = AppModel(FakePlatform(Brand(kind, "Acme"), store, FakePortal().engine, first = true))
                assertFalse(m.tour.showing.value)
                m.signOut()
                assertFalse(tour(store).showing.value)
            }
        }

    @Test
    fun everyAppHasAFewPages() {
        for (kind in Kind.entries) {
            val steps = Tour.steps(kind)
            assertEquals(if (kind == Kind.Rider) 4 else 3, steps.size, kind.id)
            assertEquals(kind.lead, steps.first().text)
            assertEquals(!kind.staff, Word.TourNews in steps.map { it.title }, kind.id)
        }
    }
}
