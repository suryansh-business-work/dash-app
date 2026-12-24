package cloud.dashapp.sdui.compose

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.unit.dp
import cloud.dashapp.sdui.Tone

/**
 * The dashapp.cloud website colours (core/platform/ui/src/theme.ts `palettes`, from the website's `_tokens.scss`).
 * Keep both in step: the portals and the app share one look in light and dark.
 */
@Immutable
data class DashPalette(
    val dark: Boolean,
    val page: Color,
    val card: Color,
    val raised: Color,
    val sunken: Color,
    val text: Color,
    val textSecondary: Color,
    val textMuted: Color,
    val border: Color,
    val borderStrong: Color,
    val accent: Color,
    val accentText: Color,
    val accentSoft: Color,
    val onAccent: Color,
    val violet: Color,
    val violetSoft: Color,
    val button: Color,
    val onButton: Color,
    val error: Color,
    val success: Color,
    val warning: Color,
) {
    /** The colour of a tone (badges, banners, KPI values). */
    fun tone(tone: String?): Color =
        when (tone) {
            Tone.ACCENT -> accentText
            Tone.INFO -> violet
            Tone.SUCCESS -> success
            Tone.WARNING -> warning
            Tone.ERROR -> error
            else -> textSecondary
        }

    /** This palette in a brand's own colour: moved towards black or white until text in it reads well on the page and on cards. */
    fun branded(color: Color): DashPalette {
        val end = if (dark) Color.White else Color.Black
        val reads = { c: Color, contrast: Float -> contrastOf(c, page) >= contrast && contrastOf(c, card) >= contrast }
        val shade = { contrast: Float -> (0..STEPS).map { lerp(color, end, it.toFloat() / STEPS) }.first { reads(it, contrast) || it == end } }
        val main = shade(MAIN_CONTRAST)
        val on = if (contrastOf(main, Color.White) >= contrastOf(main, Color.Black)) Color.White else Color.Black
        return copy(accent = main, accentText = shade(TEXT_CONTRAST), accentSoft = main.copy(alpha = BRAND_SOFT), onAccent = on, button = main, onButton = on)
    }

    /** This palette in the colour of [look]; [brand] is the business's own. */
    fun inLook(
        look: Look,
        brand: Color? = null,
    ): DashPalette = (if (look == Look.Brand) brand else look.accent)?.let(::branded) ?: this

    /** Series colours for charts, readable on [card]. */
    val series: List<Color> get() = listOf(accent, violet, success, warning, textSecondary)

    companion object {
        val Light =
            DashPalette(
                dark = false,
                page = Color(0xFFF6F5F8),
                card = Color(0xFFFFFFFF),
                raised = Color(0xFFEFEDF2),
                sunken = Color(0xFFE8E6EC),
                text = Color(0xFF121016),
                textSecondary = Color(0xFF4F4A58),
                textMuted = Color(0xFF6A6573),
                border = Color(0xFFE1DEE6),
                borderStrong = Color(0xFFCBC7D2),
                accent = Color(0xFFD10F49),
                accentText = Color(0xFFB80C3F),
                accentSoft = Color(0x14D10F49),
                onAccent = Color(0xFFFFFFFF),
                violet = Color(0xFF4A1FB8),
                violetSoft = Color(0x144A1FB8),
                button = Color(0xFF121016),
                onButton = Color(0xFFFFFFFF),
                error = Color(0xFFB42318),
                success = Color(0xFF067647),
                warning = Color(0xFF8A5A00),
            )

        val Dark =
            DashPalette(
                dark = true,
                page = Color(0xFF0D0C10),
                card = Color(0xFF16141A),
                raised = Color(0xFF1D1B22),
                sunken = Color(0xFF09080B),
                text = Color(0xFFF3F1F6),
                textSecondary = Color(0xFFAAA5B3),
                textMuted = Color(0xFF8A8594),
                border = Color(0xFF28252E),
                borderStrong = Color(0xFF3A3642),
                accent = Color(0xFFFF4D7D),
                accentText = Color(0xFFFF7D9F),
                accentSoft = Color(0x24FF4D7D),
                onAccent = Color(0xFF16040B),
                violet = Color(0xFFB49CFF),
                violetSoft = Color(0x24B49CFF),
                button = Color(0xFFF3F1F6),
                onButton = Color(0xFF0D0C10),
                error = Color(0xFFFF8A80),
                success = Color(0xFF6CE9A6),
                warning = Color(0xFFFFCC66),
            )
    }
}

private const val STEPS = 20
private const val MAIN_CONTRAST = 4.5f
private const val TEXT_CONTRAST = 6f
private const val BRAND_SOFT = 0.1f
private const val FLARE = 0.05f
private const val HEX = 16
private const val OPAQUE = 0xFF000000

/** How well [a] reads on [b], from 1 to 21 (WCAG). */
internal fun contrastOf(
    a: Color,
    b: Color,
): Float {
    val light = maxOf(a.luminance(), b.luminance()) + FLARE
    return light / (minOf(a.luminance(), b.luminance()) + FLARE)
}

/** The colour written as `#aa3300`, or null. */
fun colorOf(hex: String): Color? = Regex("^#([0-9a-fA-F]{6})$").find(hex.trim())?.let { Color(OPAQUE or it.groupValues[1].toLong(HEX)) }

/** System follows the device setting, like the website's "System" choice. */
enum class ThemeMode { System, Light, Dark }

/** The themes a person can choose from: DashApp's own look, or the same pages in another colour. */
enum class Look(
    /** What the phone remembers. */
    val id: String,
    val label: String,
    val accent: Color? = null,
) {
    /** The colour of the business the app is made for; the app knows it and its name. */
    Brand("brand", "Business"),

    /** The website's palette as it is. */
    Dash("dash", "DashApp"),
    Ocean("ocean", "Ocean", Color(0xFF0B63CE)),
    Forest("forest", "Forest", Color(0xFF1B7F4B)),
    Violet("violet", "Violet", Color(0xFF5B2BC9)),
    Amber("amber", "Amber", Color(0xFFB4540A)),
    Graphite("graphite", "Graphite", Color(0xFF4A4853)),
}

val LocalDashPalette = staticCompositionLocalOf { DashPalette.Light }

/** The palette of [mode], with [systemDark] deciding the `System` choice. */
fun paletteFor(
    mode: ThemeMode,
    systemDark: Boolean,
): DashPalette =
    when (mode) {
        ThemeMode.Light -> DashPalette.Light
        ThemeMode.Dark -> DashPalette.Dark
        ThemeMode.System -> if (systemDark) DashPalette.Dark else DashPalette.Light
    }

/** Material 3 in the website theme: accent as primary, violet as secondary, 4px corners, in the colour of [look]; [brand] is the business's own. */
@Composable
fun DashTheme(
    mode: ThemeMode = ThemeMode.System,
    look: Look = Look.Dash,
    brand: Color? = null,
    content: @Composable () -> Unit,
) {
    val plain = paletteFor(mode, isSystemInDarkTheme())
    val p = remember(plain, look, brand) { plain.inLook(look, brand) }
    val scheme =
        if (p.dark) {
            darkColorScheme(
                primary = p.accent,
                onPrimary = p.onAccent,
                secondary = p.violet,
                onSecondary = p.page,
                background = p.page,
                onBackground = p.text,
                surface = p.card,
                onSurface = p.text,
                surfaceVariant = p.raised,
                onSurfaceVariant = p.textSecondary,
                surfaceContainer = p.card,
                surfaceContainerHigh = p.raised,
                outline = p.borderStrong,
                outlineVariant = p.border,
                error = p.error,
            )
        } else {
            lightColorScheme(
                primary = p.accent,
                onPrimary = p.onAccent,
                secondary = p.violet,
                onSecondary = Color.White,
                background = p.page,
                onBackground = p.text,
                surface = p.card,
                onSurface = p.text,
                surfaceVariant = p.raised,
                onSurfaceVariant = p.textSecondary,
                surfaceContainer = p.card,
                surfaceContainerHigh = p.raised,
                outline = p.borderStrong,
                outlineVariant = p.border,
                error = p.error,
            )
        }
    val corners = RoundedCornerShape(4.dp)
    CompositionLocalProvider(LocalDashPalette provides p) {
        MaterialTheme(
            colorScheme = scheme,
            shapes = Shapes(extraSmall = corners, small = corners, medium = corners, large = RoundedCornerShape(8.dp)),
            content = content,
        )
    }
}
