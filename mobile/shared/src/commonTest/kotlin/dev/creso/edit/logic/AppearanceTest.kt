package dev.creso.edit.logic

import dev.creso.edit.api.HostTheme
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull

class AppearanceTest {
    private val oneDark = HostTheme(
        id = "creso-one-dark", name = "Creso One Dark", dark = true,
        background = "#21252B", surface = "#282C34", surfaceElevated = "#30333D", surfaceHover = "#3A3F4B",
        border = "#3E4452", text = "#ABB2BF", textMuted = "#7F848E", accent = "#61AFEF", accentText = "#000000",
        ok = "#8CC265", warn = "#D19A66", danger = "#E05561",
    )

    @Test
    fun colorsAreReadWithAndWithoutTransparency() {
        assertEquals(0xFF21252B, Appearance.parseColor("#21252B"))
        assertEquals(0x8021252B, Appearance.parseColor("#21252b80"))
        for (broken in listOf("", "21252B", "#21252", "#21252G", "#-1252B", "red")) {
            assertNull(Appearance.parseColor(broken), broken)
        }
    }

    @Test
    fun desktopModeUsesTheDesktopsColors() {
        val palette = Appearance.palette(ThemeMode.Desktop, oneDark, null, systemDark = false)
        assertEquals(0xFF21252B, palette.background)
        assertEquals(0xFF61AFEF, palette.accent)
        assertEquals(true, palette.dark)
    }

    @Test
    fun aLightThemePutsAccentTextOnOwnMessages() {
        val light = oneDark.copy(dark = false, accent = "#4F46E5", accentText = "#FFFFFF")
        val palette = assertNotNull(Appearance.paletteOf(light))
        assertEquals(0xFF4F46E5, palette.userBubble)
        assertEquals(0xFFFFFFFF, palette.userBubbleText)
    }

    @Test
    fun withoutAUsableThemeTheAppFollowsThePhone() {
        val broken = oneDark.copy(accent = "red")
        assertEquals(Appearance.LIGHT, Appearance.palette(ThemeMode.Desktop, null, oneDark, systemDark = false))
        assertEquals(Appearance.DARK, Appearance.palette(ThemeMode.Desktop, broken, null, systemDark = true))
        assertEquals(Appearance.LIGHT, Appearance.palette(ThemeMode.System, oneDark, oneDark, systemDark = false))
        assertEquals(Appearance.DARK, Appearance.palette(ThemeMode.Chosen, oneDark, null, systemDark = true))
    }

    @Test
    fun aChosenThemeWinsAndPicksUpNewColors() {
        val paper = oneDark.copy(id = "creso-paper", dark = false, background = "#F7F4EC")
        assertEquals(0xFFF7F4EC, Appearance.palette(ThemeMode.Chosen, oneDark, paper, systemDark = true).background)
        val updated = oneDark.copy(accent = "#FF0000")
        assertEquals("#FF0000", Appearance.refreshed(oneDark, listOf(updated))?.accent)
        assertEquals(oneDark, Appearance.refreshed(oneDark, emptyList()), "kept when the theme is gone")
        assertEquals(oneDark, Appearance.refreshed(oneDark, listOf(oneDark.copy(accent = "nope"))))
        assertNull(Appearance.refreshed(null, listOf(updated)))
    }
}
