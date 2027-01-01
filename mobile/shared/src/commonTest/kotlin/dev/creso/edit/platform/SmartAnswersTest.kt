package dev.creso.edit.platform

import dev.creso.edit.logic.ConnectionPath
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertNull

/** The answers of `mobile/smart-connect/src/computers.rs`. */
class SmartAnswersTest {
    @Test
    fun aPairingSaysWhatTheComputerIs() {
        val paired = smartPairing("""{"access":"{}","computer":"d1","host_id":"h1","connects":true}""")
        assertIs<SmartPairing.Paired>(paired)
        assertEquals(listOf("smart://d1", "{}", "h1", true), listOf(paired.address, paired.access, paired.hostId, paired.connects))
        val older = smartPairing("""{"access":"{}","computer":"d1","host_id":null,"connects":false}""")
        assertNull(assertIs<SmartPairing.Paired>(older).hostId)
    }

    @Test
    fun aProblemIsNamed() {
        val problems = listOf("damaged", "used", "too_often", "not_understood", "not_reachable", "something new")
        val named = problems.map { smartPairing("""{"problem":"$it"}""") }
        assertEquals(SmartPairing.Problem.entries + SmartPairing.Problem.NotReachable, named)
    }

    @Test
    fun aChangeIsAWayOrANewAccess() {
        assertEquals(ConnectionPath.Relay("relay.creso.dev"), SmartEvent.read("""{"path":"relay","relay":"relay.creso.dev"}""").way)
        assertEquals(ConnectionPath.LocalNetwork, SmartEvent.read("""{"path":"lan"}""").way)
        val none = SmartEvent.read("""{"path":null}""")
        assertEquals(null to null, none.way to none.access)
        assertEquals("{}", SmartEvent.read("""{"access":"{}"}""").access)
    }

    @Test
    fun onlyTheHostOfAnAddressIsLookedAt() {
        val addresses = listOf("http://10.0.0.2:4789", "https://box.local", "http://[fe80::1]:4789")
        assertEquals(listOf("10.0.0.2", "box.local", "fe80::1"), addresses.map(::hostIn))
    }
}
