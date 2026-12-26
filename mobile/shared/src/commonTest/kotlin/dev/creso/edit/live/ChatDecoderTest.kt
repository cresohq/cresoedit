package dev.creso.edit.live

import dev.creso.edit.api.MessageRole
import dev.creso.edit.api.RunState
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.jsonObject
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNotSame
import kotlin.test.assertSame

class ChatDecoderTest {
    private val raw = json(
        """{"summary":{"chat_id":"c","workspace_id":"w","run_state":"working"},
            "messages":[{"id":1,"role":"User","text":"hi"},{"id":2,"role":"Assistant","text":"Hel"}]}""",
    ).jsonObject
    private val first = decodeChat(raw, null)

    private fun patched(patch: String) = decodeChat(applyPatch(raw, json(patch)).jsonObject, first)

    @Test
    fun aStreamedUpdateChangesOnlyItsMessage() {
        val next = patched("""{"o":{"messages":{"n":2,"l":[[1,{"o":{"text":{"a":"lo"}}}]]}}}""")
        assertEquals("Hello", next.detail.messages[1].text)
        assertSame(first.detail.head, next.detail.head)
        assertSame(first.detail.messages[0], next.detail.messages[0])
        assertNotSame(first.detail.messages[1], next.detail.messages[1])
    }

    @Test
    fun aChangeOfTheHeadKeepsEveryMessage() {
        val next = patched("""{"o":{"summary":{"o":{"run_state":{"v":"idle"}}}}}""")
        assertEquals(RunState.Idle, next.detail.summary.runState)
        assertSame(first.detail.messages, next.detail.messages)
    }

    @Test
    fun aFullReloadKeepsWhatIsEqual() {
        val next = decodeChat(json(raw.toString()).jsonObject, first)
        assertSame(first.detail.head, next.detail.head)
        assertSame(first.detail.messages[1], next.detail.messages[1])
    }

    @Test
    fun unknownFieldsAndValuesOfNewerComputersAreIgnored() {
        val next = decodeChat(
            json(
                """{"summary":{"chat_id":"c","workspace_id":"w","run_state":"dreaming","mood":"good"},
                    "hologram":{},"messages":[{"id":1,"role":"Robot","text":"x","smell":3}]}""",
            ).jsonObject,
            null,
        )
        assertEquals(RunState.Idle, next.detail.summary.runState)
        assertEquals(MessageRole.System, next.detail.messages.single().role)
    }

    @Test
    fun whatIsNoChatIsRefused() {
        assertFailsWith<SerializationException> { decodeChat(json("{}").jsonObject, null) }
    }
}
