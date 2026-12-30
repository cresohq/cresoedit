package dev.creso.edit.logic

import dev.creso.edit.api.ApiFixtures
import dev.creso.edit.api.field
import kotlinx.serialization.json.jsonPrimitive
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The app reads what a real CresoEdit encrypted. */
class ReadNotificationTest {
    private val fixture = ApiFixtures.read("push.json")
    private val message = fixture.field("message").jsonPrimitive.content
    private val right = NotificationKey(fixture.field("key").jsonPrimitive.content)
    private val wrong = NotificationKey("A".repeat(43))

    @Test
    fun theKeyTellsWhichComputerItWas() {
        val read = assertNotNull(NotificationKeys(computers = mapOf("a" to wrong, "b" to right)).read(message))
        assertEquals("b", read.computer)
        val expected = fixture.field("contents")
        val shown = assertNotNull(read.message)
        assertEquals(
            listOf("title", "project", "text", "tag").map { expected.field(it).jsonPrimitive.content },
            listOf(shown.title, shown.project, shown.text, shown.tag),
        )
        assertEquals(NotificationTarget("b", "ws-1", "chat-1", isApproval = true), shown.target("b"))
    }

    @Test
    fun aComputerThatWasTurnedOffIsStillKnown() {
        assertTrue(assertNotNull(NotificationKeys(computers = mapOf("a" to right.copy(muted = true))).read(message)).isMuted)
    }

    @Test
    fun nothingElseIsRead() {
        val keys = NotificationKeys(computers = mapOf("a" to right))
        val changed = message.dropLast(3) + if (message.endsWith("AAA")) "BBB" else "AAA"
        for (other in listOf("", "AAAA", "not base64!", changed)) assertNull(keys.read(other), other)
        for (key in listOf(wrong, NotificationKey(""), NotificationKey("?"), NotificationKey("AAAA"))) {
            assertNull(NotificationKeys(computers = mapOf("a" to key)).read(message), key.key)
        }
    }
}
