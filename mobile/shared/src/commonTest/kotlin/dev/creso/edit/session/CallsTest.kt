package dev.creso.edit.session

import dev.creso.edit.api.CallCommand
import dev.creso.edit.call.CallChoice
import dev.creso.edit.call.CallStatus
import dev.creso.edit.live.ChatRef
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

@OptIn(ExperimentalCoroutinesApi::class)
class CallsTest {
    private val shop = ChatRef("w1", "c1")
    private val blog = ChatRef("w2", "c1")

    private fun test(block: suspend TestScope.(TestApp) -> Unit) = runTest {
        val phone = TestApp(this)
        phone.show()
        block(phone)
    }

    private fun TestScope.open(phone: TestApp, chat: ChatRef = shop) {
        phone.app.calls.open(assertNotNull(phone.app.selected), phone.session, chat)
        runCurrent()
    }

    @Test
    fun aCallGoesOnBehindTheScreenAndInTheBackground() = test { phone ->
        val desk = phone.paired("desk")
        assertTrue(phone.callAudio.sounds.isEmpty(), "nothing listens before the first call")
        open(phone)
        desk.calls.single().start()
        runCurrent()
        phone.app.calls.hide()
        phone.app.visibilityChanged(false)
        runCurrent()
        val call = assertNotNull(phone.app.calls.current)
        assertEquals(CallStatus.Listening, call.status)
        assertFalse(phone.app.calls.isShown)
        phone.app.calls.show()
        assertTrue(phone.app.calls.isShown)
        open(phone)
        assertEquals(1, desk.calls.size, "the running call is shown again")
        call.hangUp()
        phone.app.calls.hide()
        assertNull(phone.app.calls.current)
    }

    @Test
    fun aTapOutsideOfTheAppShowsTheRunningCall() = test { phone ->
        val desk = phone.paired("desk")
        phone.app.calls.returnTo()
        assertFalse(phone.app.calls.isShown)
        assertEquals(0, phone.app.calls.returns, "without a call, nothing on the screen closes")
        open(phone)
        desk.calls.single().start()
        runCurrent()
        phone.app.calls.hide()
        phone.app.calls.returnTo()
        assertTrue(phone.app.calls.isShown)
        phone.app.calls.returnTo()
        assertEquals(2, phone.app.calls.returns, "it may be covered although it is shown")
    }

    @Test
    fun aCallWithAnotherChatTakesThePlaceOfTheRunningOne() = test { phone ->
        val desk = phone.paired("desk")
        open(phone)
        desk.calls.single().start()
        runCurrent()
        open(phone, blog)
        assertEquals(2, desk.calls.size)
        assertTrue(desk.calls.first().isClosed)
        assertEquals<CallCommand>(CallCommand.Start(null, "w2", "c1", language = "de-DE"), desk.calls.last().said.first())
        val desktop = assertNotNull(phone.app.selected)
        assertTrue(phone.app.calls.isIn(desktop, blog))
        assertFalse(phone.app.calls.isIn(desktop, shop))
        // After hanging up, the same chat gets a new call.
        assertNotNull(phone.app.calls.current).hangUp()
        assertFalse(phone.app.calls.isIn(desktop, blog))
        open(phone, blog)
        assertEquals(3, desk.calls.size)
    }

    @Test
    fun anotherOrARemovedComputerEndsTheCall() = test { phone ->
        val laptop = phone.paired("laptop")
        val desk = phone.paired("desk")
        open(phone)
        phone.app.select(phone.app.computers.first().id)
        runCurrent()
        assertTrue(desk.calls.single().isClosed)
        assertNull(phone.app.calls.current)
        open(phone)
        phone.app.remove(assertNotNull(phone.app.selectedId))
        runCurrent()
        assertTrue(laptop.calls.single().isClosed)
        assertTrue(phone.callAudio.sounds.all { it.isClosed })
    }

    @Test
    fun theChoiceIsRememberedPerComputer() = test { phone ->
        val desk = phone.paired("desk")
        val id = assertNotNull(phone.app.selectedId)
        phone.app.calls.choose(id) { it.copy(voice = "ryan") }
        open(phone)
        desk.calls.single().start()
        runCurrent()
        val start = CallCommand.Start(null, "w1", "c1", "ryan", "de-DE")
        assertEquals<CallCommand>(start, desk.calls.single().said.first())
        phone.restart()
        assertEquals(listOf("serena", "ryan"), phone.app.calls.choice(id).voices)
        assertEquals("ryan", phone.app.calls.choice(id).voice)
        phone.app.remove(id)
        assertNull(phone.app.calls.choice(id).voice)
    }

    @Test
    fun theChoiceOfAnOlderAppKeepsItsLanguageAndVoice() = test { phone ->
        val old = """{"provider":"codex","profile_id":"work","model":"fast","voice":"ryan","language":"fr-FR","voices":["ryan"]}"""
        phone.settings.set("call.desk", old)
        assertEquals(CallChoice("ryan", "fr-FR", listOf("ryan")), CallChoice.load(phone.settings, "desk"))
    }
}
