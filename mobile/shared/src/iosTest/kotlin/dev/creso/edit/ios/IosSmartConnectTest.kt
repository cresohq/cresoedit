package dev.creso.edit.ios

import dev.creso.edit.api.ApiRequest
import dev.creso.edit.api.NoAnswerException
import dev.creso.edit.api.SmartTransport
import dev.creso.edit.logic.ConnectionPath
import dev.creso.edit.platform.NotPaired
import dev.creso.edit.platform.SmartPairing
import kotlinx.coroutines.runBlocking
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertIs
import kotlin.test.assertNull

/** The native library is a part of the app and answers. What it does is tested in `crates/creso-smart`. */
class IosSmartConnectTest {
    private val smart = IosSmartConnect()

    @Test
    fun whatIsNoInvitationIsRefused() = runBlocking {
        assertNull(smart.relayOf("http://192.168.1.5:4789"))
        assertEquals(SmartPairing.Problem.Damaged, smart.pair("CRESO-CONNECT-1.grüße", "iPhone", null))
    }

    @Test
    fun anAccessThatCannotBeReadAsksToPairAgain() = runBlocking {
        val error = assertFailsWith<NoAnswerException> { smart.client("smart://d1", """{"token":"abc"}""") }
        assertIs<NotPaired>(error.cause)
        val answer = SmartTransport(smart, "smart://d1", """{"token":"abc"}""").request(ApiRequest("GET", "/api/v1/me"))
        assertEquals(401, answer.status)
    }

    @Test
    fun theWayToAnEnteredAddressIsNamedOnlyWhereItIsSure() = runBlocking {
        assertEquals(ConnectionPath.Tailscale, smart.pathTo("http://100.100.1.2:4789"))
        assertEquals(ConnectionPath.EnteredAddress, smart.pathTo("https://example.com"))
    }
}
