package dev.creso.edit.session

import dev.creso.edit.api.ApiResponse
import dev.creso.edit.logic.AppVersion
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.days
import kotlin.time.Duration.Companion.hours

/** Looking for a newer version of the app. */
class AppUpdatesTest {
    private fun test(installed: String? = "1.0.0", block: suspend TestScope.(TestApp, FakeComputer) -> Unit) = runTest {
        val phone = TestApp(this, updatableVersion = installed)
        val github = FakeComputer("github").also { phone.computers[AppUpdates.GITHUB_API] = it }
        block(phone, github)
    }

    /** GitHub has [tags]; those in [drafts] are not published yet. */
    private fun FakeComputer.has(vararg tags: String, drafts: Set<String> = emptySet()) {
        val refs = tags.joinToString(",") { """{"ref":"refs/tags/mobile-v$it","url":"https://example.com"}""" }
        answers["GET $TAGS"] = ApiResponse(200, "[$refs]")
        for (tag in tags) answers["GET $RELEASES$tag"] = if (tag in drafts) ApiResponse(404, "{}") else ApiResponse(200, "{}")
    }

    private fun version(text: String) = AppVersion.parse(text)
    private fun TestApp.reopen() {
        app.visibilityChanged(false)
        show()
    }

    @Test
    fun announcesTheNewestVersion() = test { phone, github ->
        github.has("1.0.0", "1.9.0", "1.10.0")
        phone.show()
        assertEquals(version("1.10.0"), phone.app.updates.available)
        assertEquals(version("1.10.0"), phone.app.updates.announced)
        assertEquals("https://github.com/cresohq/cresoedit/releases/tag/mobile-v1.10.0", AppUpdates.pageOf(checkNotNull(version("1.10.0"))))
    }

    @Test
    fun saysNothingWithoutANewerVersion() = test("1.2.0") { phone, github ->
        github.has("1.0.0", "1.2.0")
        phone.show()
        assertNull(phone.app.updates.available)
        assertEquals(1, github.requests.size)
    }

    @Test
    fun aVersionCountsOnceItIsPublished() = test { phone, github ->
        github.has("1.1.0", "1.2.0", drafts = setOf("1.2.0"))
        phone.show()
        assertEquals(version("1.1.0"), phone.app.updates.available)
        github.has("1.1.0", "1.2.0")
        phone.clock.at += 1.days
        phone.reopen()
        assertEquals(version("1.2.0"), phone.app.updates.available)
    }

    @Test
    fun asksOnlyOnceADayAndOnlyWhenOpened() = test { phone, github ->
        github.has("1.0.0")
        phone.show()
        phone.clock.at += 23.hours
        phone.reopen()
        phone.restart()
        assertEquals(1, github.requests.size)
        phone.clock.at += 1.hours
        assertEquals(1, github.requests.size)
        phone.reopen()
        assertEquals(2, github.requests.size)
    }

    @Test
    fun aClockThatWasSetBackDoesNotStopTheChecks() = test { phone, github ->
        github.has("1.0.0")
        phone.show()
        phone.clock.at -= 400.days
        phone.reopen()
        assertEquals(2, github.requests.size)
    }

    @Test
    fun asksAgainAfterNoAnswerButNotAfterARefusal() = test { phone, github ->
        github.reachable = false
        phone.show()
        github.reachable = true
        github.answers["GET $TAGS"] = ApiResponse(403, """{"message":"API rate limit exceeded"}""")
        phone.reopen()
        phone.reopen()
        assertEquals(1, github.requests.size)
        assertTrue(phone.toasts().isEmpty())
    }

    @Test
    fun aRefusalOrNonsenseKeepsWhatIsKnown() = test { phone, github ->
        github.has("1.1.0")
        phone.show()
        for (answer in listOf(ApiResponse(500, ""), ApiResponse(200, "<html>"), ApiResponse(200, "{}"))) {
            github.answers["GET $TAGS"] = answer
            phone.clock.at += 1.days
            phone.reopen()
            assertEquals(version("1.1.0"), phone.app.updates.available)
        }
    }

    @Test
    fun aRefusedLookupOfAReleaseKeepsWhatIsKnown() = test { phone, github ->
        github.has("1.1.0", "1.2.0")
        phone.show()
        for (status in listOf(403, 429, 500)) {
            github.answers["GET ${RELEASES}1.2.0"] = ApiResponse(status, "{}")
            phone.clock.at += 1.days
            phone.reopen()
            assertEquals(version("1.2.0"), phone.app.updates.available)
        }
    }

    @Test
    fun aVersionThatWasPutOffIsOnlyInTheSettings() = test { phone, github ->
        github.has("1.1.0")
        phone.show()
        phone.app.updates.hide()
        phone.restart()
        assertNull(phone.app.updates.announced)
        assertEquals(version("1.1.0"), phone.app.updates.available)
        github.has("1.1.0", "1.2.0")
        phone.clock.at += 1.days
        phone.reopen()
        assertEquals(version("1.2.0"), phone.app.updates.announced)
    }

    @Test
    fun theHintIsGoneAfterInstalling() = test { phone, github ->
        github.has("1.1.0")
        phone.show()
        phone.restart()
        assertEquals(version("1.1.0"), phone.app.updates.announced)
        phone.updatableVersion = "1.1.0"
        phone.restart()
        assertNull(phone.app.updates.available)
    }

    @Test
    fun turnedOffItAsksNothing() = test { phone, github ->
        github.has("1.1.0")
        phone.show()
        phone.app.updates.enable(false)
        assertNull(phone.app.updates.available)
        phone.clock.at += 2.days
        phone.restart()
        assertEquals(2, github.requests.size)
        phone.app.updates.enable(true)
        phone.reopen()
        assertEquals(version("1.1.0"), phone.app.updates.available)
    }

    @Test
    fun anAppFromAStoreNeverAsks() = test(installed = null) { phone, github ->
        github.has("1.1.0")
        phone.show()
        assertNull(phone.app.updates.installed)
        assertTrue(github.requests.isEmpty())
    }

    private companion object {
        const val TAGS = "/repos/cresohq/cresoedit/git/matching-refs/tags/mobile-v"
        const val RELEASES = "/repos/cresohq/cresoedit/releases/tags/mobile-v"
    }
}
