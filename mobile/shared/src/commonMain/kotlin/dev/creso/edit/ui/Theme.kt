package dev.creso.edit.ui

import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import dev.creso.edit.logic.Appearance
import dev.creso.edit.logic.Palette

/** The app's colors, from the desktop's theme or the built-in ones. */
@Immutable
class CresoColors(palette: Palette) {
    val dark = palette.dark
    val background = Color(palette.background)
    val surface = Color(palette.surface)
    val elevated = Color(palette.surfaceElevated)
    val hover = Color(palette.surfaceHover)
    val border = Color(palette.border)
    val text = Color(palette.text)
    val muted = Color(palette.textMuted)
    val accent = Color(palette.accent)
    val onAccent = Color(palette.accentText)
    val userBubble = Color(palette.userBubble)
    val onUserBubble = Color(palette.userBubbleText)
    val ok = Color(palette.ok)
    val warn = Color(palette.warn)
    val danger = Color(palette.danger)
    val subagent = if (dark) Color(0xFFC084FC) else Color(0xFF9333EA)

    /** Text on a filled button of [color]. */
    fun on(color: Color): Color = if (color == accent) onAccent else if (luminance(color) > 0.45f) Color.Black else Color.White

    private fun luminance(color: Color): Float = 0.299f * color.red + 0.587f * color.green + 0.114f * color.blue
}

/** Background for a badge or banner of this color. */
fun Color.soft(): Color = copy(alpha = 0.16f)

private val LocalColors = staticCompositionLocalOf { CresoColors(Appearance.DARK) }

object Creso {
    val colors: CresoColors
        @Composable @ReadOnlyComposable get() = LocalColors.current
}

@Composable
fun CresoTheme(palette: Palette, content: @Composable () -> Unit) {
    val colors = remember(palette) { CresoColors(palette) }
    CompositionLocalProvider(LocalColors provides colors) {
        MaterialTheme(colorScheme = remember(colors) { scheme(colors) }, content = content)
    }
}

private fun scheme(c: CresoColors): ColorScheme = (if (c.dark) darkColorScheme() else lightColorScheme()).copy(
    primary = c.accent, onPrimary = c.onAccent,
    primaryContainer = c.accent, onPrimaryContainer = c.onAccent,
    secondary = c.accent, onSecondary = c.onAccent,
    secondaryContainer = c.hover, onSecondaryContainer = c.text,
    tertiary = c.subagent,
    tertiaryContainer = c.hover, onTertiaryContainer = c.text,
    background = c.background, onBackground = c.text,
    surface = c.surface, onSurface = c.text,
    surfaceVariant = c.elevated, onSurfaceVariant = c.muted,
    surfaceTint = c.surface,
    surfaceBright = c.elevated, surfaceDim = c.background,
    surfaceContainerLowest = c.background, surfaceContainerLow = c.surface,
    surfaceContainer = c.surface, surfaceContainerHigh = c.elevated, surfaceContainerHighest = c.elevated,
    outline = c.border, outlineVariant = c.border,
    error = c.danger, onError = c.on(c.danger),
)
