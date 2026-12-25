package cloud.dashapp.sdui

import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertNotEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

class SchemaTest {
    private val screenJson =
        """
        {
          "schema": 1, "id": "support", "title": "Support",
          "state": { "tickets.status": "open", "count": 2 },
          "root": {
            "type": "column", "id": "root", "gap": 12, "future": { "x": 1 },
            "children": [
              { "type": "text", "text": "Hello", "style": "title" },
              { "type": "button", "label": "New ticket", "enabled": true, "ratio": 0.5,
                "onClick": [ { "type": "navigate", "route": "ticket/new" }, { "type": "teleport", "to": "mars" } ] },
              { "type": "hologram", "visibleWhen": { "signal": "tickets.status", "op": "eq", "value": "open" } }
            ]
          },
          "on": { "ticket.message": [ { "type": "reload" }, { "type": "fly" } ] },
          "extraKey": true
        }
        """.trimIndent()

    @Test
    fun parsesAScreenWithUnknownKeysTypesAndActions() {
        val s = Screen.parse(screenJson)
        assertEquals("support", s.id)
        assertEquals("Support", s.title)
        assertTrue(s.supported)
        assertEquals(JsonPrimitive("open"), s.state["tickets.status"])
        val root = s.root
        assertEquals("column", root.type)
        assertEquals("root", root.id)
        assertEquals(12, root.int("gap"))
        assertEquals(listOf("text", "button", "hologram"), root.children.map { it.type })
        val button = root.children[1]
        assertEquals("New ticket", button.string("label"))
        assertEquals(true, button.bool("enabled"))
        assertEquals(0.5, button.double("ratio"))
        assertEquals(listOf(Action.Navigate("ticket/new"), Action.Unknown("teleport")), button.actions("onClick"))
        assertEquals(Condition("tickets.status", "eq", JsonPrimitive("open")), root.children[2].visibleWhen)
        assertEquals(listOf(Action.Reload, Action.Unknown("fly")), s.on["ticket.message"])
        assertEquals("Node(column#root)", root.toString())
        assertEquals("Node(text)", root.children[0].toString())
    }

    @Test
    fun nodeAccessorsAreNullSafe() {
        val n = Node(buildJsonObject { put("type", "x"); put("n", 3); put("s", "t") })
        assertNull(n.id)
        assertNull(n.string("n"))
        assertNull(n.int("s"))
        assertNull(n.bool("missing"))
        assertNull(n.obj("s"))
        assertNull(n.array("s"))
        assertEquals(emptyList(), n.strings("s"))
        assertEquals(emptyList(), n.actions("missing"))
        assertEquals(emptyList(), n.nodes("missing"))
        assertNull(n.condition("missing"))
        assertNull(n.visibleWhen)
        assertEquals(emptyList(), n.children)
        assertEquals(n, Node(n.props))
        assertEquals(n.hashCode(), Node(n.props).hashCode())
        assertNotEquals<Any>(n, "x")
    }

    @Test
    fun nodeHelpersReadListsAndNestedNodes() {
        val n =
            SduiJson.decodeFromString(
                NodeSerializer,
                """{"type":"tabs","labels":["A",1,"B"],"tabs":[{"type":"text"}],"style":{"a":1},"onClick":{"type":"back"}}""",
            )
        assertEquals(listOf("A", "1", "B"), n.strings("labels"))
        assertEquals(listOf("text"), n.nodes("tabs").map { it.type })
        assertEquals(1, n.obj("style")?.size)
        assertEquals(listOf(Action.Back), n.actions("onClick"))
        assertEquals(n.props, SduiJson.parseToJsonElement(SduiJson.encodeToString(NodeSerializer, n)))
    }

    @Test
    fun aNodeWithoutATypeIsRefused() {
        assertFailsWith<SerializationException> { Node(buildJsonObject { put("id", "x") }) }
    }

    @Test
    fun aNewerSchemaIsNotSupported() {
        val s = Screen.parse("""{"schema": 99, "id": "x", "root": {"type": "text"}}""")
        assertFalse(s.supported)
    }

    @Test
    fun parsesListsChatsNavAndSignals() {
        val page =
            ListPage.parse(
                SduiJson.parseToJsonElement(
                    """{"items":[{"id":"1","title":"Website","badge":{"text":"Live","tone":"success"},
                    "onClick":[{"type":"navigate","route":"project/1"}]}],"total":41,"page":2,"pageSize":20}""",
                ),
            )
        assertEquals("Website", page.items.single().title)
        assertEquals(Badge("Live", Tone.SUCCESS), page.items.single().badge)
        assertEquals(listOf(Action.Navigate("project/1")), page.items.single().onClick)
        assertTrue(page.hasMore)
        assertFalse(ListPage(total = 40, page = 2, pageSize = 20).hasMore)

        val thread =
            ChatThread.parse(
                SduiJson.parseToJsonElement(
                    """{"messages":[{"id":"m","body":"Hi","authorName":"Asha","role":"client","mine":true,"at":"2026-12-13T10:00:00Z"}],"canSend":false}""",
                ),
            )
        assertTrue(thread.messages.single().mine)
        assertFalse(thread.canSend)

        val nav = SduiJson.decodeFromString(Nav.serializer(), """{"items":[{"id":"d","label":"Dashboard","route":"dashboard","badge":2}]}""")
        assertEquals(2, nav.items.single().badge)
        assertNull(nav.signalsUrl)

        val batch = SduiJson.decodeFromString(SignalBatch.serializer(), """{"cursor":"5","items":[{"name":"ticket.message"}]}""")
        assertEquals(JsonNull, batch.items.single().data ?: JsonNull)
    }

    @Test
    fun actionsRoundTripAndSkipUnknownOnes() {
        val list =
            listOf(
                Action.Navigate("a"),
                Action.Back,
                Action.Reload,
                Action.Request(url = "/api/x", body = JsonPrimitive("\$signal:a"), busy = "b", onSuccess = listOf(Action.Toast("ok"))),
                Action.Emit("e"),
                Action.Set("s", JsonPrimitive(1)),
                Action.OpenUrl("https://dashapp.cloud"),
                Action.Share("Green tea", "/shop/acme/p/tea"),
                Action.SwitchOrg("acme"),
                Action.Confirm("Sure?", then = listOf(Action.Back)),
                Action.Unknown("later"),
            )
        val encoded = Actions.encode(list)
        assertEquals(list.size - 1, encoded.size)
        assertEquals(list.dropLast(1), Actions.parse(encoded))
        assertEquals(emptyList(), Actions.parse(JsonPrimitive(3)))
        assertEquals(listOf(Action.Unknown("navigate")), Actions.parse(SduiJson.parseToJsonElement("""{"type":"navigate"}""")))
        assertTrue(Actions.parse(SduiJson.parseToJsonElement("""[{"route":"x"}]""")).single() is Action.Unknown)
        assertTrue(Actions.parse(SduiJson.parseToJsonElement("""[5]""")).single() is Action.Unknown)
    }
}
