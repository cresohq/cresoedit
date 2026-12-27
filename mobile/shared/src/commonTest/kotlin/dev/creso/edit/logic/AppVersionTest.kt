package dev.creso.edit.logic

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

class AppVersionTest {
    private fun version(text: String) = checkNotNull(AppVersion.parse(text))

    @Test
    fun comparesNumbersAndNotText() {
        assertTrue(version("1.10.0") > version("1.9.9"))
        assertTrue(version("2.0.0") > version("1.99.99"))
        assertTrue(version("1.2.4") > version("1.2.3"))
        assertEquals(version("1.2.3"), version("1.2.3"))
        assertEquals("1.10.0", version("1.10.0").toString())
    }

    @Test
    fun readsNothingElse() {
        for (text in listOf("", "1.2", "1.2.3.4", "v1.2.3", "1.2.3-beta", "1.2.x", "99999999999.0.0")) {
            assertNull(AppVersion.parse(text), text)
        }
    }
}
