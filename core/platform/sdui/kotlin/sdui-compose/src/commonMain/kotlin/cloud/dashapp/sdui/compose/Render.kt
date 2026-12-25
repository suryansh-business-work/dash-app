package cloud.dashapp.sdui.compose

import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import cloud.dashapp.sdui.Action
import cloud.dashapp.sdui.ActionRunner
import cloud.dashapp.sdui.Condition
import cloud.dashapp.sdui.Conditions
import cloud.dashapp.sdui.InEnglish
import cloud.dashapp.sdui.Node
import cloud.dashapp.sdui.Phrasebook
import cloud.dashapp.sdui.SignalBus
import cloud.dashapp.sdui.SignalStore
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull

/** Draws one node type. Apps add their own types by passing a bigger registry to [ScreenHost]. */
typealias NodeRenderer = @Composable (Node, RenderScope) -> Unit

/** What every renderer reads: the screen's signals, the event bus, the network and the action runner. */
class RenderScope(
    val store: SignalStore,
    val bus: SignalBus,
    val client: SduiClient,
    val runner: ActionRunner,
    val registry: Map<String, NodeRenderer> = Components.defaults,
    /** Called for a node type the registry lacks (logged by the app; the node renders nothing). */
    val onUnknown: (String) -> Unit = {},
    val pictures: Pictures = Pictures(client),
    /** The renderer's own words. */
    val words: Phrasebook = InEnglish,
)

/** Renders [node] when its `visibleWhen` holds; unknown types render nothing. */
@Composable
fun Render(
    node: Node,
    scope: RenderScope,
) {
    if (!scope.holds(node.visibleWhen)) return
    val renderer = scope.registry[node.type]
    if (renderer == null) {
        remember(node.type) { scope.onUnknown(node.type) }
        return
    }
    renderer(node, scope)
}

@Composable
fun RenderChildren(
    node: Node,
    scope: RenderScope,
) {
    node.children.forEach { Render(it, scope) }
}

/** The current value of a state signal, recomposing when it changes. */
@Composable
fun RenderScope.value(name: String?): JsonElement {
    if (name.isNullOrEmpty()) return JsonNull
    val v by remember(name) { store.signal(name).flow }.collectAsState()
    return v
}

/** Whether [c] holds now; recomposes when a signal it reads changes. */
@Composable
fun RenderScope.holds(c: Condition?): Boolean {
    if (c == null) return true
    val names = remember(c) { Conditions.signalsIn(c) }
    val flow = remember(names) { store.watch(names) }
    flow.collectAsState(initial = emptyMap()).value
    return Conditions.evaluate(c, store)
}

/** A click handler that runs [actions] (with an optional event payload) without blocking the UI. */
@Composable
fun RenderScope.onClick(actions: List<Action>): (() -> Unit)? {
    if (actions.isEmpty()) return null
    val launcher = rememberCoroutineScope()
    return { launcher.launch { runner.run(actions) } }
}

/** The renderers for every type the servers send (`core/platform/sdui/rust/src/ui.rs`). */
object Components {
    val defaults: Map<String, NodeRenderer> =
        mapOf(
            "column" to { n, s -> ColumnNode(n, s) },
            "row" to { n, s -> RowNode(n, s) },
            "grid" to { n, s -> GridNode(n, s) },
            "card" to { n, s -> CardNode(n, s) },
            "section" to { n, s -> SectionNode(n, s) },
            "text" to { n, _ -> TextNode(n) },
            "badge" to { n, _ -> BadgeNode(n) },
            "image" to { n, s -> ImageNode(n, s) },
            "qr" to { n, _ -> QrNode(n) },
            "kpi" to { n, s -> KpiNode(n, s) },
            "progress" to { n, _ -> ProgressNode(n) },
            "keyValue" to { n, _ -> KeyValueNode(n) },
            "chart" to { n, _ -> ChartNode(n) },
            "funnel" to { n, _ -> FunnelNode(n) },
            "timeline" to { n, s -> TimelineNode(n, s) },
            "list" to { n, s -> ListNode(n, s) },
            "textField" to { n, s -> TextFieldNode(n, s) },
            "select" to { n, s -> SelectNode(n, s) },
            "capture" to { n, s -> CaptureNode(n, s) },
            "button" to { n, s -> ButtonNode(n, s) },
            "tabs" to { n, s -> TabsNode(n, s) },
            "chat" to { n, s -> ChatNode(n, s) },
            "banner" to { n, _ -> BannerNode(n) },
            "empty" to { n, _ -> EmptyNode(n) },
            "divider" to { _, _ -> DividerNode() },
            "link" to { n, s -> LinkNode(n, s) },
        )
}
