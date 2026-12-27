package dev.creso.edit.session

import dev.creso.edit.api.CallCommand
import dev.creso.edit.call.CallStatus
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
    private fun test(block: suspend TestScope.(TestApp) -> Unit) = runTest {
        val phone = TestApp(this)
        phone.show()
        block(phone)
    }

    private fun TestScope.open(phone: TestApp, conversation: String? = null) {
        phone.app.calls.open(assertNotNull(phone.app.selected), phone.session, conversation)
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
        open(phone, "talk-1")
        assertEquals(1, desk.calls.size, "the running call is shown again")
        call.hangUp()
        phone.app.calls.hide()
        assertNull(phone.app.calls.current)
    }

    @Test
    fun anotherConversationTakesThePlaceOfTheRunningOne() = test { phone ->
        val desk = phone.paired("desk")
        open(phone)
        desk.calls.single().start(conversation = "shop")
        runCurrent()
        open(phone, "blog")
        assertEquals(2, desk.calls.size)
        assertTrue(desk.calls.first().isClosed)
        assertEquals<CallCommand>(CallCommand.Start(language = "de-DE", conversationId = "blog"), desk.calls.last().said.first())
        // The computer no longer has it and begins a new one.
        desk.calls.last().start(conversation = "new")
        runCurrent()
        assertEquals("new", phone.app.calls.current?.conversation)
        open(phone)
        assertEquals<CallCommand>(CallCommand.Start(language = "de-DE"), desk.calls.last().said.first())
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
        phone.app.calls.choose(id) { it.copy(model = "slow").withProvider("claude").copy(voice = "ryan") }
        open(phone)
        desk.calls.single().start()
        runCurrent()
        val start = CallCommand.Start(provider = "claude", voice = "ryan", language = "de-DE")
        assertEquals<CallCommand>(start, desk.calls.single().said.first())
        phone.restart()
        assertEquals(listOf("serena", "ryan"), phone.app.calls.choice(id).voices)
        assertEquals("claude", phone.app.calls.choice(id).provider)
        phone.app.remove(id)
        assertNull(phone.app.calls.choice(id).provider)
    }
}
