package dev.creso.edit.logic

import dev.creso.edit.api.FileMention
import dev.creso.edit.api.PromptCommand
import dev.creso.edit.api.PromptCommands
import dev.creso.edit.api.PromptSkill
import kotlin.test.Test
import kotlin.test.assertEquals

class MentionsTest {
    /** The word in [marked], where `|` is the caret: its first sign, its query, and whether it starts the message. */
    private fun wordAt(marked: String, vararg picked: String): String? {
        val caret = marked.indexOf('|')
        val message = marked.removeRange(caret, caret + 1)
        val word = TypedWord.at(message, caret, picked.toList()) ?: return null
        assertEquals(caret, word.end, marked)
        return "${message[word.start]}${word.query}" + if (word.startsMessage) " first" else ""
    }

    @Test
    fun aWordOpensAListOnlyWhereTheComputerOpensOne() {
        val cases = listOf(
            "/|" to "/ first",
            "/re|" to "/re first",
            "\n  /re|  \nmore" to "/re first",
            "Look\n/re|" to "/re",
            "Look /re|" to null,
            "/re| more" to null,
            "/home/me|" to null,
            "//|" to null,
            "|/re" to null,
            "re|" to null,
            "@|" to "@ first",
            "Fix @src/ma|" to "@src/ma",
            "Fix @ma| now" to "@ma",
            "Fix @ma|in" to null,
            "me@example|" to null,
            "@me@example|" to null,
            "a @ b|" to null,
            "@${"a".repeat(256)}|" to "@${"a".repeat(256)} first",
            "@${"ä".repeat(129)}|" to null,
        )
        for ((marked, wanted) in cases) assertEquals(wanted, wordAt(marked), marked)
    }

    @Test
    fun whatIsPickedOpensNoListAgain() {
        assertEquals(null, wordAt("Fix @main.rs|", "@main.rs"))
        assertEquals(null, wordAt("Fix @my| file.txt", "@my file.txt"))
        assertEquals("@main.rs.bak", wordAt("Fix @main.rs.bak|", "@main.rs"))
        assertEquals(null, wordAt("/review|", "/review"))
    }

    @Test
    fun commandsComeBeforeSkillsAndOnlyAtTheStart() {
        val offered = PromptCommands(
            listOf(PromptCommand("prepare"), PromptCommand("Review"), PromptCommand("clear")),
            listOf(PromptSkill("recap"), PromptSkill("prefer"), PromptSkill("review")),
        )
        fun names(message: String): List<String> {
            val word = checkNotNull(TypedWord.at(message, message.length, emptyList()))
            return Mentions.commands(word, offered).map {
                when (it) {
                    is Suggestion.Command -> it.command.name
                    is Suggestion.Skill -> "skill ${it.text}"
                    is Suggestion.File -> error("no file")
                }
            }
        }
        assertEquals(listOf("Review", "prepare", "skill /recap", "skill /skill:review"), names("/re"))
        assertEquals(listOf("skill /recap", "skill /skill:review"), names("Then\n/re"))
        assertEquals(emptyList(), names("/home"))
    }

    @Test
    fun aSecondFileWithTheSameNameGetsItsPath() {
        val first = FileMention("app/main.rs", "@main.rs")
        assertEquals("@main.rs", Mentions.textFor("app/main.rs", emptyList()))
        assertEquals("@main.rs", Mentions.textFor("app/main.rs", listOf(first)))
        assertEquals("@lib/main.rs", Mentions.textFor("lib/main.rs", listOf(first)))
        assertEquals("@./main.rs", Mentions.textFor("main.rs", listOf(first)))
    }

    @Test
    fun removingAFileTakesOnlyItsOwnWords() {
        val cases = listOf(
            "Fix @app now" to "Fix now",
            "@app, then @app" to ", then ",
            "@app/main.rs me@app @app.rs" to "@app/main.rs me@app @app.rs",
            "@app notes.txt and @app" to "@app notes.txt and ",
        )
        for ((message, wanted) in cases) {
            assertEquals(wanted, Mentions.without(message, "@app", listOf("@app notes.txt")), message)
        }
    }
}
