package dev.creso.edit.session

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import dev.creso.edit.api.ApiResponse
import dev.creso.edit.api.FileMatch
import dev.creso.edit.api.FileMention
import dev.creso.edit.api.SkillMention
import dev.creso.edit.live.ChatRef
import dev.creso.edit.logic.Suggestion
import dev.creso.edit.logic.TypedWord
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.jsonObject
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The list for `/` and `@`, and what a pick does to the message. */
@OptIn(ExperimentalCoroutinesApi::class)
class SuggestionsTest {
    private val chatPath = "/api/v1/workspaces/w1/chats/c1"
    private val filesPath = "/api/v1/workspaces/w1/files"

    private inner class Desk(val phone: TestApp, val computer: FakeComputer, private val scope: TestScope) {
        val session get() = phone.session
        val chat = assertNotNull(session.openChat)
        val composer get() = chat.composer
        val list = Suggestions(session, chat)
        private var following: Job? = null

        val names get() = list.rows.map {
            when (it) {
                is Suggestion.Command -> "/${it.command.name}"
                is Suggestion.Skill -> "skill ${it.skill.name}"
                is Suggestion.File -> it.file.path
            }
        }

        /** Types [text] and does what the screen does: every change ends what ran for the one before. */
        fun type(text: String) {
            composer.edit(text, phone.clock.now())
            changed()
        }

        fun changed() {
            following?.cancel()
            following = scope.backgroundScope.launch { list.follow(list.word) }
            scope.runCurrent()
        }

        fun pick(name: String) {
            list.pick(list.rows[names.indexOf(name)])
            changed()
        }

        fun files(query: String, vararg paths: String) {
            val found = paths.joinToString(",") { """{"path":"$it","folder":false}""" }
            computer.answers["GET $filesPath?q=$query"] = ApiResponse(200, """{"files":[$found]}""")
        }

        val asked get() = computer.requests.map { it.path }.filter { "/files" in it || "/commands" in it }
    }

    private fun test(
        me: String = ""","prompt_commands":true,"file_mentions":true""",
        block: suspend TestScope.(Desk) -> Unit,
    ) = runTest {
        val phone = TestApp(this)
        phone.show()
        phone.computer("desk").apply {
            this.me = me
            answers["GET $chatPath/commands"] =
                ApiResponse(200, """{"commands":[{"name":"compact","description":""}],"skills":[{"name":"review","description":"Look"}]}""")
        }
        val computer = phone.paired("desk")
        phone.session.openChat(ChatRef("w1", "c1"))
        runCurrent()
        block(Desk(phone, computer, this))
    }

    @Test
    fun nothingIsAskedBeforeASignIsTyped() = test { desk ->
        for (text in listOf("Hello", "Hello me@example.com", "See /home/me", "1/2")) desk.type(text)
        advanceTimeBy(5_000)
        assertEquals(emptyList(), desk.asked)
        assertFalse(desk.list.isOpen)
    }

    @Test
    fun commandsAreAskedForOnceAndFilteredHere() = test { desk ->
        desk.type("/")
        assertEquals(listOf("/compact", "skill review"), desk.names)
        desk.type("/r")
        assertEquals(listOf("skill review"), desk.names)
        desk.type("/rx")
        assertFalse(desk.list.isOpen, "ordinary text is not in the way")
        assertEquals(listOf("$chatPath/commands"), desk.asked)
        desk.type("/c")
        desk.pick("/compact")
        assertEquals("/compact ", desk.composer.text)
        assertEquals(emptyList(), desk.composer.skills.toList())
        assertEquals(emptyList(), desk.computer.requestsTo("$chatPath/prompt"))
    }

    @Test
    fun filesAreAskedForAfterAPause() = test { desk ->
        desk.files("", "README.md")
        desk.files("main", "src/main.rs", "app/main.rs")
        desk.type("@")
        assertEquals(listOf("README.md"), desk.names)
        for (text in listOf("@m", "@ma", "@mai", "@main")) {
            desk.type(text)
            advanceTimeBy(Suggestions.TYPING_PAUSE / 2)
        }
        assertNull(desk.list.first, "these are still the files for an earlier word")
        assertTrue(desk.list.isLooking, "Enter must not send half a word")
        advanceTimeBy(Suggestions.TYPING_PAUSE)
        assertEquals(listOf("$filesPath?q=", "$filesPath?q=main"), desk.asked)
        assertEquals(listOf("src/main.rs", "app/main.rs"), desk.names)
        assertEquals(desk.list.rows.first(), desk.list.first)
        desk.type("@mainly")
        advanceTimeBy(1_000)
        assertTrue(desk.list.first == null && !desk.list.isLooking, "nothing fits: Enter sends")
    }

    @Test
    fun pickedFilesAndSkillsReachTheComputer() = test { desk ->
        desk.files("ma", "src/main.rs", "app/main.rs")
        desk.type("/")
        desk.pick("skill review")
        for (path in listOf("src/main.rs", "app/main.rs")) {
            desk.type(desk.composer.text + "@ma")
            advanceTimeBy(1_000)
            desk.pick(path)
        }
        assertEquals("/review @main.rs @app/main.rs ", desk.composer.text)
        ChatActions(desk.session).send(desk.chat) { error("no question") }
        runCurrent()
        assertTrue(desk.composer.isEmpty)
        val body = assertNotNull(desk.computer.requestsTo("$chatPath/prompt").single().body).jsonObject
        assertEquals(
            """[{"path":"src/main.rs","text":"@main.rs"},{"path":"app/main.rs","text":"@app/main.rs"}]""", body["files"].toString(),
        )
        assertEquals("""[{"name":"review","text":"/review"}]""", body["skills"].toString())
    }

    @Test
    fun aMessageThatIsRefusedBringsItsFilesBack() = test { desk ->
        desk.computer.answers["POST $chatPath/prompt"] = ApiResponse(400, """{"error":"‘a’ is not in this project any more."}""")
        desk.files("", "a", "b")
        desk.computer.answerMillis = 100
        desk.type("@")
        advanceTimeBy(1_000)
        desk.pick("a")
        ChatActions(desk.session).send(desk.chat) { error("no question") }
        desk.type("Next @a")
        // Another file with the same name, picked while the first message is on its way.
        val other = Suggestion.File(FileMatch("lib/a"))
        assertNull(desk.composer.pick(assertNotNull(desk.composer.typedWord), other))
        advanceTimeBy(1_000)
        assertEquals(listOf(FileMention("a", "@a"), FileMention("lib/a", "@lib/a")), desk.composer.files.toList())
        assertEquals("@a\n\nNext @lib/a ", desk.composer.text)
    }

    @Test
    fun removingAChipTakesItsWordsToo() = test { desk ->
        val composer = desk.composer
        desk.files("", "a.rs")
        desk.type("/")
        desk.pick("skill review")
        desk.type("/review look at @")
        desk.pick("a.rs")
        composer.remove(composer.files.single())
        assertEquals("/review look at ", composer.text)
        // Without its words the skill still goes with the message, and its chip says so.
        desk.type("look")
        assertEquals(listOf(SkillMention("review", "/review")), composer.skills.toList())
        composer.remove(composer.skills.single())
        assertEquals("look" to 0, composer.text to composer.skills.size)
    }

    @Test
    fun theListSaysWhyThereAreNoFiles() = test { desk ->
        desk.computer.answers["GET $filesPath?q="] = ApiResponse(409, """{"error":"Open this project."}""")
        desk.type("@")
        assertEquals("Open this project.", desk.list.note)
        desk.type("@ ")
        assertFalse(desk.list.isOpen)
        desk.files("", *emptyArray())
        desk.type("@")
        assertEquals("No files found.", desk.list.note)
    }

    @Test
    fun aClosedListStaysClosedForItsWord() = test { desk ->
        desk.files("", "a.rs")
        desk.type("@")
        desk.list.close()
        desk.type("@a")
        advanceTimeBy(1_000)
        assertFalse(desk.list.isOpen)
        assertEquals(1, desk.asked.size)
        desk.type("@a @")
        assertTrue(desk.list.isOpen)
        desk.list.close()
        desk.list.open(TypedWord.Kind.File)
        assertEquals("@a @", desk.composer.text)
        assertTrue(desk.list.isOpen)
    }

    @Test
    fun aRestoredDraftOpensNoList() = test { desk ->
        desk.type("/")
        desk.phone.restart()
        val chat = assertNotNull(desk.phone.session.openChat)
        assertEquals("/" to null, chat.composer.text to chat.composer.typedWord)
        chat.composer.edit("/r", desk.phone.clock.now())
        assertNotNull(chat.composer.typedWord)
    }

    @Test
    fun anOlderComputerIsAskedForNothing() = test(me = "") { desk ->
        for (text in listOf("/", "@")) desk.type(text)
        assertFalse(desk.list.isOpen || desk.session.offersCommands || desk.session.offersFiles)
        assertEquals(emptyList(), desk.asked)
    }

    @Test
    fun turningFilesOffHidesThemAndSendsNoneSilently() = test { desk ->
        desk.files("", "a.rs")
        desk.type("@")
        desk.pick("a.rs")
        desk.computer.emit("""{"type":"host_settings_updated","allow_approvals":true,"planned_messages":false,"file_mentions":false}""")
        runCurrent()
        desk.type("@a.rs @")
        assertFalse(desk.list.isOpen)
        ChatActions(desk.session).send(desk.chat) { error("no question") }
        assertEquals(1, desk.phone.toasts().size)
        assertEquals(emptyList(), desk.computer.requestsTo("$chatPath/prompt"))
        assertEquals(1, desk.composer.files.size)
    }

    @Test
    fun theButtonStartsAWordWhereItCounts() = test { desk ->
        val composer = desk.composer
        fun after(text: String, caret: Int, start: Composer.() -> Unit): Pair<String, Int> {
            composer.edit(TextFieldValue(text, TextRange(caret)), desk.phone.clock.now())
            composer.start()
            assertNotNull(composer.typedWord)
            return composer.text to composer.input.selection.start
        }
        assertEquals("@" to 1, after("", 0, Composer::startFile))
        assertEquals("Fix @" to 5, after("Fix", 3, Composer::startFile))
        assertEquals("Fix @ it" to 5, after("Fix it", 4, Composer::startFile))
        assertEquals("/" to 1, after("", 0, Composer::startCommand))
        assertEquals("Fix\n/" to 5, after("Fix\n", 4, Composer::startCommand))
        assertEquals("/\nFix it" to 1, after("Fix it", 3, Composer::startCommand))
    }
}
