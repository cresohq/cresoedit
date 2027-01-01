package dev.creso.edit.session

import dev.creso.edit.logic.ConnectionPath
import dev.creso.edit.platform.RenewedAccess
import dev.creso.edit.platform.SmartConnect
import dev.creso.edit.platform.SmartPairing
import dev.creso.edit.platform.SmartState
import io.ktor.client.HttpClient
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertContains
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

private const val DESK = "smart://d1"
private const val INVITATION = "INVITE-desk"

private class FakeSmart : SmartConnect {
    var answer: SmartPairing = SmartPairing.Paired(DESK, access("one"))
    val signedOut = mutableListOf<String>()
    val forgotten = mutableListOf<String>()
    val forced = mutableListOf<Pair<String, Boolean>>()
    var entered: ConnectionPath = ConnectionPath.LocalNetwork
    override val states = MutableStateFlow(emptyMap<String, SmartState>())
    override val renewed = MutableSharedFlow<RenewedAccess>(extraBufferCapacity = 4)

    override fun relayOf(text: String): String? = "relay.example.com".takeIf { text.trim() == INVITATION }
    override suspend fun pair(invitation: String, deviceName: String): SmartPairing = answer
    override suspend fun signOut(access: String): Boolean = signedOut.add(access)
    override fun client(address: String, access: String): HttpClient = error("the test has its own way")
    override fun useOnlyRelay(address: String, onlyRelay: Boolean) {
        forced += address to onlyRelay
    }

    override fun forget(address: String) {
        forgotten += address
        states.update { it - address }
    }

    override suspend fun pathTo(address: String): ConnectionPath = entered

    fun takes(path: ConnectionPath?) = states.update { it + (DESK to SmartState(path, onlyRelay = false)) }

    companion object {
        fun access(token: String) = """{"token":"$token","secret":"s"}"""
    }
}

/** Smart Connect, which only test builds have. */
@OptIn(ExperimentalCoroutinesApi::class)
class SmartConnectTest {
    private fun test(block: suspend TestScope.(TestApp, FakeSmart) -> Unit) = runTest {
        val smart = FakeSmart()
        val phone = TestApp(this, smart = smart)
        phone.show()
        block(phone, smart)
    }

    private fun TestApp.desk() = FakeComputer("Desk").also {
        computers[DESK] = it
        it.tokens += FakeSmart.access("one")
    }

    private fun TestApp.way() = app.way(assertNotNull(app.selected))

    @Test
    fun anInvitationPairsAComputerWhoseWayIsShownAsItChanges() = test { phone, smart ->
        val desk = phone.desk()
        assertNull(phone.app.pair(" $INVITATION ", "", ""))
        runCurrent()
        assertEquals("Desk", phone.app.selected?.name)
        assertEquals(listOf(FakeSmart.access("one")), phone.secrets.values.values.toList())
        assertTrue(phone.settings.values.values.none { "secret" in it })
        assertNull(phone.way(), "nobody knows it yet")
        for (path in listOf(ConnectionPath.Relay("relay.example.com"), ConnectionPath.Internet, null, ConnectionPath.LocalNetwork)) {
            smart.takes(path)
            runCurrent()
            assertEquals(path, phone.way())
        }
        // Trouble comes first, whatever was known about the way.
        desk.reachable = false
        desk.live.drop()
        runCurrent()
        assertNull(phone.way())
    }

    @Test
    fun anInvitationThatIsNoGoodLeavesNothingBehind() = test { phone, smart ->
        for ((problem, text) in listOf(
            SmartPairing.Problem.Damaged to "not complete",
            SmartPairing.Problem.Used to "used or ran out",
            SmartPairing.Problem.TooOften to "blocks further attempts",
            SmartPairing.Problem.NotUnderstood to "does not understand",
            SmartPairing.Problem.NotReachable to "No answer",
        )) {
            smart.answer = problem
            assertContains(phone.app.pair(INVITATION, "", "")?.text.orEmpty(), text)
        }
        smart.answer = SmartPairing.Paired(DESK, FakeSmart.access("one"))
        phone.desk()
        phone.secrets.works = false
        assertContains(phone.app.pair(INVITATION, "", "")?.text.orEmpty(), "could not store")
        assertEquals(listOf(FakeSmart.access("one")), smart.signedOut)
        assertEquals(emptyList(), phone.app.computers)
    }

    @Test
    fun anotherWayToAComputerIsKeptOnlyWhileItIsPaired() = test { phone, smart ->
        phone.desk()
        assertNull(phone.app.pair(INVITATION, "", ""))
        val renewed = """{"token":"one","secret":"s","relay":"https://new.example.com"}"""
        smart.renewed.emit(RenewedAccess(DESK, renewed))
        runCurrent()
        assertEquals(listOf(renewed), phone.secrets.values.values.toList())
        phone.app.ways.useOnlyRelay(assertNotNull(phone.app.selected), true)
        assertEquals(listOf(DESK to true), smart.forced)

        phone.app.remove(assertNotNull(phone.app.selectedId))
        runCurrent()
        assertEquals(listOf(renewed), smart.signedOut)
        assertEquals(listOf(DESK), smart.forgotten)
        smart.renewed.emit(RenewedAccess(DESK, renewed))
        runCurrent()
        assertEquals(emptyMap(), phone.secrets.values)
    }

    @Test
    fun pairingAgainEndsTheOldPairingAndNotTheNewOne() = test { phone, smart ->
        val desk = phone.desk()
        assertNull(phone.app.pair(INVITATION, "", ""))
        runCurrent()
        desk.tokens += FakeSmart.access("two")
        smart.answer = SmartPairing.Paired(DESK, FakeSmart.access("two"))
        desk.answerMillis = 50
        val again = async { phone.app.pair(INVITATION, "", "") }
        runCurrent()
        // The first connection with the new access already names another way, before the app has stored it.
        smart.renewed.emit(RenewedAccess(DESK, """{"token":"two","secret":"s","relay":"https://new.example.com"}"""))
        runCurrent()
        assertNull(again.await())
        runCurrent()
        assertEquals(listOf(FakeSmart.access("one")), smart.signedOut)
    }

    /** Like devices that connect with each other by themselves. */
    @Test
    fun aComputerIsListedOnceAndAnInvitationConnectsNoOtherDevices() = test { phone, smart ->
        val hosts = mutableListOf<FakeHost>()
        val (desk, laptop) = listOf("desk", "laptop").map { name ->
            val host = FakeHost(FakeComputer(name), "http://$name:4789", hosts)
            host.computer.host = host
            hosts += host
            phone.computers[host.address] = host.computer
            host
        }
        phone.computers[DESK] = desk.computer
        desk.computer.tokens += FakeSmart.access("one")
        suspend fun scan(host: FakeHost) {
            assertNull(phone.app.pair(host.address, host.computer.code, ""))
            runCurrent()
        }
        scan(desk)
        val byAddress = desk.clients.values.single()
        assertNull(phone.app.pair(INVITATION, "", ""))
        runCurrent()
        assertEquals(listOf(DESK), phone.app.computers.map { it.address })
        assertTrue(byAddress !in desk.computer.tokens, "nobody needs it any more")
        scan(laptop)
        assertEquals(emptyList(), phone.app.connections.apart)
        assertTrue(desk.id !in laptop.clients && laptop.id !in desk.clients)

        scan(desk)
        assertEquals(listOf(desk.address, laptop.address), phone.app.computers.map { it.address })
        assertEquals(listOf(FakeSmart.access("one")), smart.signedOut)
        assertEquals(listOf(DESK), smart.forgotten)
        assertTrue(desk.id in laptop.clients && laptop.id in desk.clients)
    }

    @Test
    fun aComputerWithAnAddressTellsItsWayUntilTheNetworkChanges() = test { phone, smart ->
        phone.paired("desk")
        assertEquals(ConnectionPath.LocalNetwork, phone.way())
        assertNull(phone.app.ways.onlyRelay(assertNotNull(phone.app.selected)), "there is no relay for it")
        smart.entered = ConnectionPath.EnteredAddress
        phone.networkChanges.emit(Unit)
        runCurrent()
        assertTrue(phone.way() != ConnectionPath.LocalNetwork, "that was in the other network")
    }

    @Test
    fun withoutItNothingIsKnownAboutWaysAndAnInvitationIsNoAddress() = runTest {
        val phone = TestApp(this)
        phone.show()
        phone.paired("desk")
        assertNull(phone.way())
        assertContains(phone.app.pair("$INVITATION!", "CODE", "")?.text.orEmpty(), "Enter the address")
    }

    @Test
    fun everyWayHasALabelAndAnExplanation() {
        val ways = listOf(
            ConnectionPath.LocalNetwork, ConnectionPath.Tailscale, ConnectionPath.EnteredAddress, ConnectionPath.Direct,
            ConnectionPath.Internet,
            ConnectionPath.Relay("relay.example.com"),
        )
        assertEquals(ways.size, ways.map { it.label to it.explained }.toSet().size)
        assertContains(ways.last().explained, "relay.example.com")
    }
}
