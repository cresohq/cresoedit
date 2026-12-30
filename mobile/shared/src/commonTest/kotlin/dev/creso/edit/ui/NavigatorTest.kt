package dev.creso.edit.ui

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

class NavigatorTest {
    @Test
    fun uncoveringTheScreenKeepsWhatTheUserTyped() {
        val navigator = Navigator()
        navigator.open(Overlay.Settings)
        navigator.gallery = ImageGallery(emptyList(), 0)
        navigator.uncover()
        assertNull(navigator.overlay)
        assertNull(navigator.gallery)
        val typed = Overlay.NewChat("w1")
        navigator.open(typed)
        navigator.uncover()
        assertEquals<Overlay?>(typed, navigator.overlay)
    }
}
