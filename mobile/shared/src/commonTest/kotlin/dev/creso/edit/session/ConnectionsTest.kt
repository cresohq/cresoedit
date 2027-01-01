package dev.creso.edit.session

import dev.creso.edit.live.ChatRef
import dev.creso.edit.platform.DeviceKind
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.days
import kotlin.time.Duration.Companion.minutes

/** Two computers, a phone, and a tablet that connect with each other after three scans. */
@OptIn(ExperimentalCoroutinesApi::class)
class ConnectionsTest {
    private class Home(val test: TestScope) {
        val hosts = mutableListOf<FakeHost>()
        val desk = host("desk")
        val laptop = host("laptop")
        val phone = device()
        val tablet = device(DeviceKind.IPad)

        /** Both are called the same. */
        fun host(at: String): FakeHost {
            val computer = FakeComputer("Mac")
            return FakeHost(computer, "http://$at:4789", hosts).also {
                computer.host = it
                hosts += it
            }
        }

        private fun device(kind: DeviceKind = DeviceKind.Android) = TestApp(test, device = kind).also { app ->
            hosts.forEach { app.computers[it.address] = it.computer }
            app.show()
        }

        suspend fun scan(device: TestApp, host: FakeHost) {
            assertNull(device.app.pair(host.address, host.computer.code, "")?.text)
            test.runCurrent()
        }

        fun areConnected() = desk.id in laptop.clients && laptop.id in desk.clients

        /** The app goes away and comes back later. */
        fun later(device: TestApp) {
            device.app.visibilityChanged(false)
            device.clock.at += 1.minutes
            device.show()
        }
    }

    private fun test(block: suspend TestScope.(Home) -> Unit) = runTest { block(Home(this)) }

    private fun TestApp.addresses() = app.computers.map { it.address }

    @Test
    fun threeScansConnectTwoComputersAPhoneAndATablet() = test { home ->
        home.scan(home.phone, home.desk)
        assertFalse(home.areConnected())
        home.scan(home.phone, home.laptop)
        assertTrue(home.areConnected())
        assertEquals(emptyList(), home.phone.app.connections.apart)
        home.phone.app.visibilityChanged(false)

        home.scan(home.tablet, home.desk)
        assertEquals(listOf(home.desk.address, home.laptop.address), home.tablet.addresses())
        assertEquals(home.desk.address, home.tablet.app.selected?.address, "the scanned one stays on screen")
        home.tablet.app.select(home.tablet.app.computers.last().id)
        runCurrent()
        assertEquals(ComputerStatus.Connected, home.tablet.app.status(assertNotNull(home.tablet.app.selected)))
        assertEquals(emptyList(), home.tablet.app.connections.missing)

        val tokens = home.hosts.flatMap { it.clients.values } 
        assertEquals(tokens.distinct(), tokens, "nobody has the token of another device")
        assertEquals(4, home.phone.tokens().size + home.tablet.tokens().size)
        assertEquals(setOf(home.phone.clientId, home.tablet.clientId, home.laptop.id), home.desk.clients.keys)
    }

    @Test
    fun anOlderOrUnwillingComputerIsPairedAlone() = test { home ->
        home.laptop.on = false
        home.scan(home.phone, home.desk)
        home.scan(home.phone, home.laptop)
        val old = home.phone.paired("old")
        assertEquals(3, home.phone.app.computers.size)
        assertEquals(emptyList(), home.phone.app.connections.apart)
        for (computer in listOf(home.desk.computer, home.laptop.computer, old)) {
            assertEquals(emptyList(), computer.requests.filter { "/connect/" in it.path })
        }
    }

    @Test
    fun aComputerThatIsAwayIsConnectedWhenItComesBack() = test { home ->
        home.scan(home.phone, home.desk)
        home.desk.computer.reachable = false
        home.scan(home.phone, home.laptop)
        assertFalse(home.areConnected())
        assertEquals(1, home.phone.app.connections.apart.size)
        home.phone.restart()
        assertEquals(1, home.phone.app.connections.apart.size, "the app keeps in mind what is left")

        home.desk.computer.reachable = true
        home.later(home.phone)
        assertTrue(home.areConnected())
        assertEquals(emptyList(), home.phone.app.connections.apart)
        val requests = home.hosts.sumOf { host -> host.computer.requests.count { "/connect/" in it.path } }
        home.later(home.phone)
        assertEquals(requests, home.hosts.sumOf { host -> host.computer.requests.count { "/connect/" in it.path } })
    }

    @Test
    fun whatNeverWorksIsGivenUp() = test { home ->
        home.hosts.forEach { it.reachesOthers = false }
        home.scan(home.phone, home.desk)
        home.scan(home.phone, home.laptop)
        assertEquals(1, home.phone.app.connections.apart.size)
        home.phone.clock.at += 31.days
        home.later(home.phone)
        assertEquals(emptyList(), home.phone.app.connections.apart)
    }

    @Test
    fun theTabletTellsAComputerThatIsAwayFromOneThatRefuses() = test { home ->
        home.scan(home.phone, home.desk)
        home.scan(home.phone, home.laptop)
        home.laptop.computer.reachable = false
        home.scan(home.tablet, home.desk)
        val missing = { home.tablet.app.connections.missing }
        assertEquals(listOf("Mac" to false), missing().map { it.name to it.refuses })

        // The list is open while the computer comes back.
        val watching = launch { home.tablet.app.watchOthers() }
        runCurrent()
        home.laptop.blocked += home.tablet.clientId.orEmpty()
        home.laptop.computer.reachable = true
        home.tablet.clock.at += 1.minutes
        advanceTimeBy(AppController.CHECK_AGAIN.inWholeMilliseconds + 1)
        watching.cancel()
        assertEquals(listOf(true), missing().map { it.refuses })
        assertEquals(1, home.tablet.app.computers.size)

        home.scan(home.tablet, home.laptop)
        assertEquals(emptyList(), missing())
        assertEquals(2, home.tablet.app.computers.size)
    }

    @Test
    fun revokedAndRemovedComputersDoNotComeBackByThemselves() = test { home ->
        home.scan(home.phone, home.desk)
        home.scan(home.phone, home.laptop)
        home.scan(home.tablet, home.desk)
        val laptop = { home.tablet.app.computers.find { it.hostId == home.laptop.id } }

        home.laptop.revoke(home.tablet.clientId.orEmpty())
        val watching = launch { home.tablet.app.watchOthers() }
        runCurrent()
        watching.cancel()
        assertEquals(true, laptop()?.revoked)
        home.later(home.tablet)
        assertEquals(true, laptop()?.revoked)

        home.tablet.app.remove(assertNotNull(laptop()).id)
        home.laptop.blocked.clear()
        home.tablet.restart()
        home.later(home.tablet)
        assertNull(laptop())

        home.scan(home.tablet, home.laptop)
        assertEquals(false, laptop()?.revoked)
        assertEquals(2, home.tablet.app.computers.size)
    }

    @Test
    fun aComputerIsListedOnceAlsoAtAnotherAddress() = test { home ->
        home.scan(home.phone, home.desk)
        home.scan(home.phone, home.laptop)
        home.scan(home.tablet, home.desk)
        home.tablet.app.rename(home.tablet.app.computers.last().id, "Travel")
        home.tablet.computers["http://10.0.0.7:4789"] = home.laptop.computer
        assertNull(home.tablet.app.pair("10.0.0.7", home.laptop.computer.code, "")?.text)
        runCurrent()
        assertEquals(listOf(home.desk.address, "http://10.0.0.7:4789"), home.tablet.addresses())
        assertEquals("Travel", home.tablet.app.selected?.name)
        assertEquals(1, home.laptop.clients.keys.count { it == home.tablet.clientId })
    }

    @Test
    fun aComputerFromBeforeTheUpdateIsRecognized() = test { home ->
        // Paired while it had no name for itself yet.
        home.laptop.computer.host = null
        home.scan(home.tablet, home.laptop)
        home.laptop.computer.host = home.laptop
        home.scan(home.phone, home.desk)
        home.scan(home.phone, home.laptop)
        home.scan(home.tablet, home.desk)
        assertEquals(2, home.tablet.app.computers.size)
        assertEquals(listOf(home.laptop.id, home.desk.id), home.tablet.app.computers.map { it.hostId })
        assertFalse(home.tablet.clientId in home.laptop.clients, "the old access is enough")
    }

    @Test
    fun pairingAgainWhileConnectedKeepsTheNewAccess() = test { home ->
        home.desk.on = false
        home.scan(home.phone, home.desk)
        home.desk.on = true
        val old = home.phone.tokens().single()
        home.phone.session.composer(ChatRef("w1", "c1")).edit("half a thought", home.phone.clock.now())
        // The computer ends the old connection while the new token is being stored.
        home.phone.secrets.onSet = {
            home.phone.secrets.onSet = {}
            home.desk.computer.revoke(old)
            runCurrent()
        }
        home.scan(home.phone, home.desk)
        val computer = home.phone.app.computers.single()
        assertEquals(ComputerStatus.Connected, home.phone.app.status(computer))
        assertTrue(computer.connects)
        assertEquals(listOf(home.desk.clients.getValue(home.phone.clientId.orEmpty())), home.phone.tokens())
        assertFalse(old in home.phone.tokens())
        assertEquals("half a thought", home.phone.session.composer(ChatRef("w1", "c1")).text)
    }

    @Test
    fun aRevokedComputerOnScreenConnectsWhenItsAccessComesBack() = test { home ->
        home.laptop.computer.host = null
        home.scan(home.tablet, home.laptop)
        home.laptop.computer.revokeAll()
        runCurrent()
        assertEquals(true, home.tablet.app.selected?.revoked)
        home.laptop.computer.host = home.laptop
        home.scan(home.phone, home.desk)
        home.scan(home.phone, home.laptop)
        home.scan(home.tablet, home.desk)
        home.tablet.app.select(home.tablet.app.computers.first().id)
        runCurrent()
        assertEquals(2, home.tablet.app.computers.size)
        assertEquals(ComputerStatus.Connected, home.tablet.app.status(assertNotNull(home.tablet.app.selected)))
    }

    @Test
    fun nothingIsTriedWhileTheAppIsAway() = test { home ->
        home.scan(home.phone, home.desk)
        home.desk.computer.reachable = false
        home.scan(home.phone, home.laptop)
        home.phone.app.visibilityChanged(false)
        home.desk.computer.reachable = true
        val requests = home.laptop.computer.requests.size
        home.phone.clock.at += 60.minutes
        advanceTimeBy(3_600_000)
        assertEquals(requests, home.laptop.computer.requests.size)
        assertFalse(home.areConnected())
    }
}
