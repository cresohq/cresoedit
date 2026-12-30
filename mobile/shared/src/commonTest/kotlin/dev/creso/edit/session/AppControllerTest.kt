package dev.creso.edit.session

import dev.creso.edit.api.FileMention
import dev.creso.edit.api.SkillMention
import dev.creso.edit.api.ApiResponse
import dev.creso.edit.live.ChatRef
import dev.creso.edit.platform.DeviceKind
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertContains
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.minutes

/** Pairing, several computers, and what is stored. */
@OptIn(ExperimentalCoroutinesApi::class)
class AppControllerTest {
    private fun test(block: suspend TestScope.(TestApp) -> Unit) = runTest {
        val phone = TestApp(this)
        phone.show()
        block(phone)
    }

    @Test
    fun aPairedComputerIsShownAndConnected() = test { phone ->
        val desk = phone.computer("desk", "Desk")
        assertNull(phone.app.pair("desk", " ${desk.code} ", "My phone"))
        runCurrent()
        val request = desk.requestsTo("/api/v1/pair").single()
        assertEquals("""{"code":"${desk.code}","device_label":"My phone"}""", request.body.toString())
        val computer = assertNotNull(phone.app.selected)
        assertEquals("Desk", computer.name)
        assertEquals(ComputerStatus.Connected, phone.app.status(computer))
        assertEquals(listOf("shop", "blog"), phone.session.workspaces.map { it.name })
        assertEquals("Chat c1", phone.session.chats["w1"]?.active?.single()?.title)
    }

    @Test
    fun theTokenIsOnlyInTheSecretStore() = test { phone ->
        val desk = phone.paired("desk")
        val token = desk.tokens.single()
        assertEquals(listOf(token), phone.secrets.values.values.toList())
        assertFalse(phone.settings.values.values.any { token in it })
    }

    @Test
    fun pairingSaysWhatWentWrong() = test { phone ->
        val desk = phone.computer("desk")
        assertContains(phone.app.pair("a b", desk.code, "")?.text.orEmpty(), "Enter the address")
        assertContains(phone.app.pair("desk", " ", "")?.text.orEmpty(), "one-time code")
        assertEquals("This code is not valid", phone.app.pair("desk", "WRONG", "")?.text)
        assertContains(phone.app.pair("other", desk.code, "")?.text.orEmpty(), "No answer from http://other:4789")
        desk.answers["POST /api/v1/pair"] = ApiResponse(200, "<html>")
        assertContains(phone.app.pair("desk", desk.code, "")?.text.orEmpty(), "not from CresoEdit")
        desk.answers["POST /api/v1/pair"] = ApiResponse(301, "", "https://desk.example")
        assertContains(phone.app.pair("desk", desk.code, "")?.text.orEmpty(), "https://desk.example")
        desk.answers.clear()
        phone.secrets.works = false
        assertContains(phone.app.pair("desk", desk.code, "")?.text.orEmpty(), "could not store")
        assertEquals(emptyList(), phone.app.computers)
    }

    @Test
    fun pairingAsksForTheLocalNetworkFirst() = test { phone ->
        val desk = phone.computer("desk")
        phone.network.isGranted = false
        phone.network.userAllows = false
        val problem = assertNotNull(phone.app.pair("desk", desk.code, ""))
        assertTrue(problem.needsLocalNetwork)
        assertEquals(emptyList(), desk.requests)
        phone.network.userAllows = true
        assertNull(phone.app.pair("desk", desk.code, ""))
    }

    @Test
    fun aSystemThatDoesNotTellGetsAHintInstead() = test { phone ->
        phone.network.isCertain = false
        // A domain can lead to a computer at home as well.
        for (address in listOf("192.168.1.99", "creso.example.com")) {
            val problem = assertNotNull(phone.app.pair(address, "CODE", ""))
            assertTrue(problem.needsLocalNetwork)
            assertContains(problem.text, AppController.mayBeBlocked(DeviceKind.Android))
        }
        phone.network.isCertain = true
        assertFalse(assertNotNull(phone.app.pair("192.168.1.99", "CODE", "")).needsLocalNetwork)
    }

    @Test
    fun theIPhoneIsToldWhenItNeedsHttps() = runTest {
        val phone = TestApp(this, allowsHttpEverywhere = false, device = DeviceKind.IPhone)
        phone.computer("100.101.102.103")
        assertEquals(AppController.httpsNeeded(DeviceKind.IPhone), phone.app.pair("100.101.102.103", "CODE", "")?.text)
        phone.paired("192.168.1.20")
    }

    @Test
    fun anIPadIsNotCalledAPhone() = runTest {
        val tablet = TestApp(this, allowsHttpEverywhere = false, device = DeviceKind.IPad)
        tablet.network.isCertain = false
        val problems = listOf("100.101.102.103", "192.168.1.99").map { assertNotNull(tablet.app.pair(it, "CODE", "")).text }
        for (problem in problems) {
            assertContains(problem, "iPad")
            assertFalse(problem.contains("phone", ignoreCase = true), problem)
        }
    }

    @Test
    fun theDemoNeedsNoPermission() = test { phone ->
        phone.network.isGranted = false
        phone.app.openDemo()
        advanceTimeBy(5_000)
        assertEquals(0, phone.network.asked)
        assertEquals(ComputerStatus.Connected, phone.app.status(assertNotNull(phone.app.selected)))
        phone.app.openDemo()
        assertEquals(1, phone.app.computers.size)
    }

    @Test
    fun onlyTheSelectedComputerIsConnected() = test { phone ->
        val desk = phone.paired("desk")
        val laptop = phone.paired("laptop")
        val (first, second) = phone.app.computers
        assertEquals(second, phone.app.selected)
        assertTrue(desk.connections.all { it.isClosed })
        assertFalse(laptop.live.isClosed)
        phone.app.select(first.id)
        runCurrent()
        assertFalse(desk.live.isClosed)
        assertTrue(laptop.connections.all { it.isClosed })
    }

    @Test
    fun anUnreachableComputerDoesNotAffectTheOthers() = test { phone ->
        val desk = phone.paired("desk")
        phone.paired("laptop")
        val (first, second) = phone.app.computers
        desk.reachable = false
        val watching = launch { phone.app.watchOthers() }
        runCurrent()
        watching.cancel()
        assertEquals(ComputerStatus.NotReachable, phone.app.status(first))
        assertEquals(ComputerStatus.Connected, phone.app.status(second))
        phone.app.select(first.id)
        runCurrent()
        assertEquals(ComputerStatus.NotReachable, phone.app.status(first))
        desk.reachable = true
        phone.app.retry()
        runCurrent()
        assertEquals(ComputerStatus.Connected, phone.app.status(first))
    }

    @Test
    fun theListNoticesAComputerThatComesBack() = test { phone ->
        val desk = phone.paired("desk")
        phone.paired("laptop")
        val first = phone.app.computers.first()
        desk.reachable = false
        val watching = launch { phone.app.watchOthers() }
        runCurrent()
        assertEquals(ComputerStatus.NotReachable, phone.app.status(first))
        desk.reachable = true
        advanceTimeBy(AppController.CHECK_AGAIN.inWholeMilliseconds + 1)
        assertEquals(ComputerStatus.Connected, phone.app.status(first))
        watching.cancel()
        val requests = desk.requests.size
        advanceTimeBy(60_000)
        assertEquals(requests, desk.requests.size, "a closed list asks nobody")
    }

    @Test
    fun aNewNetworkConnectsAtOnce() = test { phone ->
        val desk = phone.paired("desk")
        val status = { phone.app.status(phone.app.computers.single()) }
        phone.app.visibilityChanged(false)
        desk.silent = true
        phone.show()
        assertEquals(ComputerStatus.Connecting, status())
        desk.silent = false
        phone.networkChanges.tryEmit(Unit)
        runCurrent()
        assertEquals(ComputerStatus.Connected, status())

        phone.app.visibilityChanged(false)
        runCurrent()
        val connections = desk.connections.size
        phone.networkChanges.tryEmit(Unit)
        runCurrent()
        assertEquals(connections, desk.connections.size, "nothing happens while the app is away")
    }

    @Test
    fun aRevokedDeviceIsToldAndItsTokenForgotten() = test { phone ->
        val desk = phone.paired("desk")
        desk.revokeAll()
        runCurrent()
        val computer = assertNotNull(phone.app.selected)
        assertEquals(ComputerStatus.Revoked, phone.app.status(computer))
        assertEquals(emptyMap(), phone.secrets.values)
        phone.restart()
        assertEquals(ComputerStatus.Revoked, phone.app.status(assertNotNull(phone.app.selected)))

        phone.paired("desk")
        assertEquals(computer.id, phone.app.selected?.id)
        assertEquals(ComputerStatus.Connected, phone.app.status(assertNotNull(phone.app.selected)))
    }

    @Test
    fun aComputerThatIsNotShownCanBeRevokedToo() = test { phone ->
        val desk = phone.paired("desk")
        phone.paired("laptop")
        desk.revokeAll()
        val watching = launch { phone.app.watchOthers() }
        runCurrent()
        watching.cancel()
        assertEquals(ComputerStatus.Revoked, phone.app.status(phone.app.computers.first()))
        assertEquals(ComputerStatus.Connected, phone.app.status(phone.app.computers.last()))
    }

    @Test
    fun removingAComputerRevokesOnlyThatDevice() = test { phone ->
        val desk = phone.paired("desk")
        val laptop = phone.paired("laptop")
        phone.app.remove(phone.app.computers.last().id)
        runCurrent()
        assertEquals(emptySet(), laptop.tokens)
        assertEquals(1, desk.tokens.size)
        assertEquals(listOf(desk.tokens.single()), phone.secrets.values.values.toList())
        assertEquals("desk", phone.app.selected?.name)
        assertEquals(ComputerStatus.Connected, phone.app.status(assertNotNull(phone.app.selected)))
    }

    @Test
    fun removingAComputerThatIsAsleepStillForgetsIt() = test { phone ->
        val desk = phone.paired("desk")
        desk.reachable = false
        phone.app.remove(phone.app.computers.single().id)
        runCurrent()
        assertEquals(emptyList(), phone.app.computers)
        assertEquals(emptyMap(), phone.secrets.values)
        assertNull(phone.app.session)
    }

    @Test
    fun pairingAgainReplacesTheTokenAndLogsTheOldOneOut() = test { phone ->
        val desk = phone.paired("desk")
        phone.app.rename(phone.app.computers.single().id, " Office ")
        val old = desk.tokens.single()
        phone.paired("desk")
        assertEquals("Office", phone.app.computers.single().name)
        assertFalse(old in desk.tokens)
        assertEquals(desk.tokens.toList(), phone.secrets.values.values.toList())
        phone.app.rename(phone.app.computers.single().id, " ")
        assertEquals("desk", phone.app.computers.single().name)
    }

    @Test
    fun aLostKeyMeansPairingAgain() = test { phone ->
        phone.paired("desk")
        phone.secrets.values.clear()
        phone.restart()
        assertEquals(ComputerStatus.Revoked, phone.app.status(assertNotNull(phone.app.selected)))
    }

    @Test
    fun aKeyThatCannotBeReadNowKeepsTheComputer() = test { phone ->
        phone.paired("desk")
        phone.secrets.readable = false
        phone.restart()
        assertEquals(ComputerStatus.NotReachable, phone.app.status(assertNotNull(phone.app.selected)))
        assertContains(phone.toasts().single(), "could not decrypt")
        assertEquals(1, phone.secrets.values.size)
        phone.secrets.readable = true
        phone.app.retry()
        runCurrent()
        assertEquals(ComputerStatus.Connected, phone.app.status(assertNotNull(phone.app.selected)))
    }

    @Test
    fun aUsedCodeIsNotLostWhenTheConnectionDropsRightAfter() = test { phone ->
        val desk = phone.computer("desk", "Desk")
        desk.lostAnswers["GET /api/v1/me"] = 1
        assertNull(phone.app.pair("desk", desk.code, ""))
        runCurrent()
        assertEquals(desk.tokens.toList(), phone.secrets.values.values.toList())
        val computer = assertNotNull(phone.app.selected)
        assertEquals("Desk", computer.name, "the name follows with the connection")
        assertEquals(ComputerStatus.Connected, phone.app.status(computer))
    }

    @Test
    fun aTokenThatCannotBeStoredIsLoggedOut() = test { phone ->
        val desk = phone.computer("desk")
        phone.secrets.works = false
        assertContains(phone.app.pair("desk", desk.code, "")?.text.orEmpty(), "could not store")
        assertEquals(emptySet(), desk.tokens)
    }

    @Test
    fun draftsOutliveBeingPairedAgain() = test { phone ->
        val desk = phone.paired("desk")
        val draft = { phone.session.composer(ChatRef("w1", "c1")) }
        draft().edit("half a thought", phone.clock.now())
        desk.revokeAll()
        runCurrent()
        phone.paired("desk")
        assertEquals("half a thought", draft().text)
        draft().edit("a whole thought", phone.clock.now())
        phone.paired("desk")
        assertEquals("a whole thought", draft().text)
    }

    @Test
    fun nothingRunsWhileTheAppIsAway() = test { phone ->
        val desk = phone.paired("desk")
        phone.app.visibilityChanged(false)
        runCurrent()
        assertTrue(desk.connections.all { it.isClosed })
        val (requests, connections) = desk.requests.size to desk.connections.size
        advanceTimeBy(3_600_000)
        assertEquals(requests, desk.requests.size)
        assertEquals(connections, desk.connections.size)
        phone.show()
        assertFalse(desk.live.isClosed)
        assertTrue(desk.requests.size > requests, "the app catches up")
    }

    @Test
    fun theAppOpensWhereItWasLeft() = test { phone ->
        phone.paired("desk")
        phone.session.selectWorkspace("w2")
        phone.session.selectTab(HomeTab.Git)
        phone.session.openChat(ChatRef("w2", "c1"))
        phone.session.openChat?.composer?.edit("half a thought", phone.clock.now())
        phone.session.openChat?.composer?.files?.add(FileMention("src/a.rs", "@a.rs"))
        phone.session.openChat?.composer?.skills?.add(SkillMention("review", "/review"))
        phone.restart()
        assertEquals("w2", phone.session.selectedWorkspace)
        assertEquals(HomeTab.Git, phone.session.tab)
        val picked = listOf(FileMention("src/a.rs", "@a.rs")) to listOf(SkillMention("review", "/review"))
        assertEquals(Draft("half a thought", picked.first, picked.second), phone.session.openChat?.composer?.draft)

        phone.app.visibilityChanged(false)
        phone.clock.at += 31.minutes
        val place = assertNotNull(Place.load(phone.settings, phone.app.computers.single().id))
        assertNotNull(place.chat)
        phone.session.closeChat()
        place.restoreInto(phone.session, phone.clock.now().epochSeconds)
        assertNull(phone.session.openChat, "after a while the app starts with the list")
    }
}
