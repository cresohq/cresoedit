package dev.creso.edit.live

import dev.creso.edit.api.CresoJson
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertSame

internal fun json(text: String): JsonElement = CresoJson.parseToJsonElement(text.trimIndent())

internal fun jsonObject(text: String): JsonObject = json(text).jsonObject

class PatchTest {
    private val chat = json(
        """{"summary":{"title":"#1","run_state":"working"},"messages":[{"id":1,"text":"hi"},{"id":2,"text":"Hel"}],"can_steer":true}""",
    )

    @Test
    fun aPatchAppendsReplacesAddsAndRemoves() {
        val next = applyPatch(
            chat,
            json(
                """{"o":{"summary":{"o":{"run_state":{"v":"idle"}}},"messages":{"n":3,"l":[
                    [1,{"o":{"text":{"a":"lo 👋"}}}],[2,{"v":{"id":3,"text":"x"}}]]}},"x":["can_steer"]}""",
            ),
        )
        assertEquals(
            json(
                """{"summary":{"title":"#1","run_state":"idle"},
                    "messages":[{"id":1,"text":"hi"},{"id":2,"text":"Hello 👋"},{"id":3,"text":"x"}]}""",
            ),
            next,
        )
        assertSame(chat.jsonObject["messages"]?.jsonArray?.first(), next.jsonObject["messages"]?.jsonArray?.first())
    }

    @Test
    fun aListCanShrink() {
        assertEquals(json("[1]"), applyPatch(json("[1,2,3]"), json("""{"n":1,"l":[]}""")))
    }

    @Test
    fun aPatchThatDoesNotFitIsRefused() {
        val misfits = listOf(
            null to """{"a":"x"}""",
            json("5") to """{"a":"x"}""",
            null to """{"o":{}}""",
            json("[]") to """{"n":2,"l":[]}""",
            json("[]") to """{"n":2,"l":[[1,{"v":1}]]}""",
            json("[]") to """{"n":1,"l":[[0]]}""",
            json("\"x\"") to "{}",
            json("\"x\"") to "[]",
        )
        for ((value, patch) in misfits) {
            assertFailsWith<PatchMismatchException>("$value $patch") { applyPatch(value, json(patch)) }
        }
    }
}
