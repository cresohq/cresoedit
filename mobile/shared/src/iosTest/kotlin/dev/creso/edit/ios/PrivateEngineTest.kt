package dev.creso.edit.ios

import platform.Foundation.NSURLRequestReloadIgnoringLocalCacheData
import platform.Foundation.NSURLSessionConfiguration
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull

class PrivateEngineTest {
    @Test
    fun tokensAndChatsNeverReachTheDisk() {
        val session = NSURLSessionConfiguration.defaultSessionConfiguration
        assertNotNull(session.URLCache, "iOS caches unless it is told not to")
        session.leavesNoTraces()
        assertNull(session.URLCache)
        assertNull(session.HTTPCookieStorage)
        assertNull(session.URLCredentialStorage)
        assertEquals(NSURLRequestReloadIgnoringLocalCacheData, session.requestCachePolicy)
    }
}
