package dev.creso.edit.logic

import dev.creso.edit.api.HostTheme
import kotlinx.serialization.Serializable

/** What the app looks like: the desktop's theme, the phone's light or dark setting, or a pick. */
@Serializable
enum class ThemeMode { Desktop, System, Chosen }

/** Colors of the whole app as `0xAARRGGBB`. */
data class Palette(
    val dark: Boolean,
    val background: Long,
    val surface: Long,
    val surfaceElevated: Long,
    val surfaceHover: Long,
    val border: Long,
    val text: Long,
    val textMuted: Long,
    val accent: Long,
    val accentText: Long,
    val userBubble: Long,
    val userBubbleText: Long,
    val ok: Long,
    val warn: Long,
    val danger: Long,
)

/** Picks the app's colors (`web/host_theme.js`). */
object Appearance {
    val DARK = Palette(
        dark = true,
        background = 0xFF0C0F14, surface = 0xFF141922, surfaceElevated = 0xFF1B2230,
        surfaceHover = 0xFF232C3D, border = 0xFF252F40, text = 0xFFEDF2F7, textMuted = 0xFF8B9BB4,
        accent = 0xFF38BDF8, accentText = 0xFF06131C,
        userBubble = 0xFF1E3A5F, userBubbleText = 0xFFF0F9FF,
        ok = 0xFF22C55E, warn = 0xFFF59E0B, danger = 0xFFEF4444,
    )
    val LIGHT = Palette(
        dark = false,
        background = 0xFFF4F6F9, surface = 0xFFFFFFFF, surfaceElevated = 0xFFEEF2F7,
        surfaceHover = 0xFFE2E8F0, border = 0xFFD8E0EC, text = 0xFF111827, textMuted = 0xFF5A687C,
        accent = 0xFF0284C7, accentText = 0xFFFFFFFF,
        userBubble = 0xFF0284C7, userBubbleText = 0xFFFFFFFF,
        ok = 0xFF16A34A, warn = 0xFFD97706, danger = 0xFFDC2626,
    )

    /** Without a usable theme for the mode, the app follows the phone's setting. */
    fun palette(mode: ThemeMode, desktop: HostTheme?, chosen: HostTheme?, systemDark: Boolean): Palette {
        val picked = when (mode) {
            ThemeMode.Desktop -> desktop
            ThemeMode.Chosen -> chosen
            ThemeMode.System -> null
        }
        return picked?.let(::paletteOf) ?: if (systemDark) DARK else LIGHT
    }

    /** Colors of a desktop theme, or `null` when one of them is not a hex color. */
    fun paletteOf(theme: HostTheme): Palette? {
        val accent = parseColor(theme.accent) ?: return null
        val surface = parseColor(theme.surface) ?: return null
        val text = parseColor(theme.text) ?: return null
        val accentText = parseColor(theme.accentText) ?: return null
        return Palette(
            dark = theme.dark,
            background = parseColor(theme.background) ?: return null,
            surface = surface,
            surfaceElevated = parseColor(theme.surfaceElevated) ?: return null,
            surfaceHover = parseColor(theme.surfaceHover) ?: return null,
            border = parseColor(theme.border) ?: return null,
            text = text,
            textMuted = parseColor(theme.textMuted) ?: return null,
            accent = accent,
            accentText = accentText,
            userBubble = if (theme.dark) mix(accent, surface, 0.3) else accent,
            userBubbleText = if (theme.dark) text else accentText,
            ok = parseColor(theme.ok) ?: return null,
            warn = parseColor(theme.warn) ?: return null,
            danger = parseColor(theme.danger) ?: return null,
        )
    }

    /** `#RRGGBB` or `#RRGGBBAA` as `0xAARRGGBB`. */
    fun parseColor(value: String): Long? {
        val digits = value.removePrefix("#")
        if (digits.length == value.length || digits.length !in setOf(6, 8)) return null
        if (!digits.all { it in '0'..'9' || it.lowercaseChar() in 'a'..'f' }) return null
        val number = digits.toLong(16)
        return if (digits.length == 6) 0xFF000000 or number else (number shr 8) or ((number and 0xFF) shl 24)
    }

    /** [share] of [first] mixed with [second], as an opaque color. */
    private fun mix(first: Long, second: Long, share: Double): Long {
        var mixed = 0xFF000000
        for (shift in listOf(16, 8, 0)) {
            val a = (first shr shift) and 0xFF
            val b = (second shr shift) and 0xFF
            mixed = mixed or ((a * share + b * (1 - share)).toLong() shl shift)
        }
        return mixed
    }

    /** The newest colors of the picked theme, or the cached ones when the list lacks it. */
    fun refreshed(chosen: HostTheme?, themes: List<HostTheme>): HostTheme? =
        themes.find { chosen != null && it.id == chosen.id && paletteOf(it) != null } ?: chosen
}
