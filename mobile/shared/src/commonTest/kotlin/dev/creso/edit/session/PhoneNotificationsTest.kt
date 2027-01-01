package dev.creso.edit.session

import dev.creso.edit.api.ApiResponse
import dev.creso.edit.logic.NotificationKinds
import dev.creso.edit.logic.NotificationMessage
import dev.creso.edit.logic.NotificationTarget
import dev.creso.edit.platform.DeviceKind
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
class PhoneNotificationsTest {
    private val path = "/api/v1/notifications"

    /** What the computer was told: `on <address>`, or `off`. */
    private fun FakeComputer.told() = requestsTo(path).mapNotNull {
        when (it.method) {
            "PUT" -> "on " + Regex("address-\\d+").find(it.body.toString())!!.value
            "DELETE" -> "off"
            else -> null
        }
    }

    private fun FakeComputer.sendsNotifications(on: Boolean = false, key: String = "server-key") {
        me = ""","notifications":{"on":$on}"""
        answers["GET $path"] = ApiResponse(200, """{"google_key":"$key"}""")
    }

    private suspend fun TestScope.withOne(test: suspend TestApp.(FakeComputer) -> Unit) {
        val phone = TestApp(this)
        phone.show()
        phone.computer("a").sendsNotifications()
        val computer = phone.paired("a")
        phone.test(computer)
    }

    private fun TestApp.id(name: String) = app.computers.first { name in it.address }.id

    private fun TestScope.turnOn(phone: TestApp, computer: FakeComputer) {
        phone.app.notifications.turnOn(phone.id(computer.name))
        runCurrent()
        computer.sendsNotifications(on = true)
    }

    @Test
    fun they_are_off_until_the_user_turns_them_on() = runTest {
        withOne { computer ->
            assertFalse(app.notifications.choice(id("a")).on)
            assertEquals(emptyList(), notifications.registrations)
            assertEquals(emptyList(), computer.requestsTo(path))

            turnOn(this, computer)
            assertNull(app.notifications.problem)
            assertTrue(app.notifications.choice(id("a")).on)
            assertEquals(listOf("server-key"), notifications.registrations)
            assertEquals(listOf("on address-1"), computer.told())
            val body = computer.requestsTo(path).last().body.toString()
            val key = notifications.stored.computers.getValue(id("a")).key
            assertEquals("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8", key)
            assertTrue("\"key\":\"$key\"" in body, body)
            assertTrue("\"finished\":true" in body, body)
            assertFalse(settings.values.values.any { key in it || "address-1" in it }, "secrets are not in the settings")

            restart()
            assertEquals(listOf("on address-1"), computer.told(), "it knows already")
        }
    }

    @Test
    fun the_user_is_asked_once_for_each_computer() = runTest {
        withOne { computer ->
            assertEquals(id("a"), app.asksForNotifications?.id)
            restart()
            assertEquals(id("a"), app.asksForNotifications?.id, "no answer yet, as after an update of the app")
            app.decideNotifications(id("a"), on = false)
            runCurrent()
            assertNull(app.asksForNotifications)
            assertEquals(emptyList(), computer.requestsTo(path))
            restart()
            assertNull(app.asksForNotifications)

            computer("b").sendsNotifications()
            val second = paired("b")
            assertEquals(id("b"), app.asksForNotifications?.id)
            app.decideNotifications(id("b"), on = true)
            runCurrent()
            assertNull(app.asksForNotifications)
            assertTrue(app.notifications.choice(id("b")).on)
            assertEquals(listOf("on address-1"), second.told())
            app.notifications.turnOff(id("b"))
            runCurrent()
            assertNull(app.asksForNotifications)
        }
    }

    @Test
    fun a_problem_after_the_question_is_shown_and_it_does_not_come_back() = runTest {
        withOne { _ ->
            notifications.userAllows = false
            app.decideNotifications(id("a"), on = true)
            runCurrent()
            assertEquals(listOf("Notifications are still off. " + PhoneNotifications.blocked(DeviceKind.Android)), toasts())
            assertFalse(app.notifications.choice(id("a")).on)
            restart()
            assertNull(app.asksForNotifications)
        }
    }

    @Test
    fun nobody_is_asked_where_there_are_no_notifications() = runTest {
        withOne { _ ->
            notifications.unavailable = "No Google"
            assertNull(app.asksForNotifications)
            notifications.unavailable = null
            app.openDemo()
            runCurrent()
            assertNull(app.asksForNotifications)
        }
    }

    @Test
    fun what_goes_wrong_leaves_them_off() = runTest {
        withOne { computer ->
            fun problem(): String? {
                app.notifications.turnOn(id("a"))
                runCurrent()
                assertFalse(app.notifications.choice(id("a")).on)
                assertTrue(notifications.stored.computers.isEmpty())
                return app.notifications.problem?.text
            }
            notifications.unavailable = "No Google"
            assertEquals("No Google", problem())
            notifications.unavailable = null
            notifications.userAllows = false
            assertEquals(PhoneNotifications.blocked(DeviceKind.Android), problem())
            assertTrue(assertNotNull(app.notifications.problem).isBlocked)
            notifications.userAllows = true
            notifications.answers = false
            assertEquals(PhoneNotifications.noAddress(DeviceKind.Android), problem())
            notifications.answers = true
            notifications.keys.works = false
            assertEquals(PhoneNotifications.notStored(DeviceKind.Android), problem())
            notifications.keys.works = true
            computer.answers["PUT $path"] = ApiResponse(500, """{"error":"Disk full"}""")
            assertEquals("Disk full", problem())
            computer.answers["GET $path"] = ApiResponse(503, """{"error":"Not reachable"}""")
            assertEquals("Not reachable", problem())
        }
    }

    @Test
    fun the_kinds_and_the_lock_screen_can_be_changed() = runTest {
        withOne { computer ->
            turnOn(this, computer)
            app.notifications.setKinds(id("a"), NotificationKinds(finished = false))
            runCurrent()
            assertEquals(2, computer.told().size)
            assertTrue("\"finished\":false" in computer.requestsTo(path).last().body.toString())
            app.notifications.showNames(true)
            runCurrent()
            assertTrue(notifications.stored.showNames)
            restart()
            assertTrue(app.notifications.showNames)
            assertFalse(app.notifications.choice(id("a")).kinds.finished)
        }
    }

    @Test
    fun turning_them_off_reaches_a_computer_that_is_away_later() = runTest {
        withOne { computer ->
            turnOn(this, computer)
            computer.reachable = false
            app.notifications.turnOff(id("a"))
            runCurrent()
            assertTrue(notifications.stored.computers.getValue(id("a")).muted)
            assertNull(notifications.address, "nobody else needs it")
            computer.reachable = true
            computer.sendsNotifications(on = false)
            restart()
            assertEquals(listOf("on address-1", "off"), computer.told())
            assertTrue(notifications.stored.computers.isEmpty())
            restart()
            assertEquals(2, computer.told().size)
        }
    }

    @Test
    fun a_new_address_goes_to_every_computer() = runTest {
        withOne { first ->
            computer("b").sendsNotifications()
            val second = paired("b")
            turnOn(this, first)
            turnOn(this, second)
            assertEquals("b", app.selected?.name)
            notifications.address = "address-7"
            restart()
            for (computer in listOf(first, second)) {
                assertEquals(listOf("on address-1", "on address-7"), computer.told(), computer.name)
            }
        }
    }

    @Test
    fun a_replaced_server_key_needs_a_new_address() = runTest {
        withOne { first ->
            computer("b").sendsNotifications(key = "newer-key")
            val second = paired("b")
            turnOn(this, first)
            turnOn(this, second)
            assertEquals(listOf("on address-2"), second.told())
            restart()
            assertEquals(listOf("on address-1", "on address-2"), first.told())
        }
    }

    @Test
    fun when_one_computer_dropped_the_address_every_other_gets_the_new_one_too() = runTest {
        withOne { first ->
            computer("b").sendsNotifications()
            val second = paired("b")
            turnOn(this, first)
            turnOn(this, second)
            second.sendsNotifications(on = false)
            restart()
            for (computer in listOf(first, second)) {
                assertEquals(listOf("on address-1", "on address-2"), computer.told(), computer.name)
            }
        }
    }

    @Test
    fun an_address_the_computer_dropped_is_registered_again_with_its_newest_key() = runTest {
        withOne { computer ->
            turnOn(this, computer)
            computer.sendsNotifications(on = false, key = "newer-key")
            restart()
            assertEquals("newer-key", notifications.registrations.last())
            assertEquals(listOf("on address-1", "on address-2"), computer.told())
        }
    }

    @Test
    fun a_removed_computer_is_told_as_soon_as_it_answers() = runTest {
        withOne { computer ->
            turnOn(this, computer)
            computer.reachable = false
            app.remove(id("a"))
            runCurrent()
            assertNull(notifications.address)
            assertEquals(1, computer.tokens.size)
            assertTrue(secrets.values.keys.any { it.startsWith("token.") })
            computer.reachable = true
            restart()
            assertTrue(computer.tokens.isEmpty())
            assertTrue(notifications.stored.computers.isEmpty())
            assertTrue(secrets.values.keys.none { it.startsWith("token.") }, "${secrets.values.keys}")
        }
    }

    @Test
    fun a_revoked_phone_forgets_its_address_and_gets_a_new_one_after_pairing_again() = runTest {
        withOne { computer ->
            turnOn(this, computer)
            computer.revokeAll()
            runCurrent()
            assertNull(notifications.address)
            assertTrue(notifications.stored.computers.isEmpty())
            computer.sendsNotifications(on = false)
            paired("a")
            assertEquals(listOf("on address-1", "on address-2"), computer.told())
        }
    }

    @Test
    fun an_older_cresoedit_is_never_asked() = runTest {
        val phone = TestApp(this)
        phone.show()
        val computer = phone.paired("a")
        assertNull(phone.session.me?.notifications)
        assertNull(phone.app.asksForNotifications)
        assertEquals(emptyList(), computer.requestsTo(path))
    }

    @Test
    fun notifications_go_when_the_app_shows_it_or_it_was_answered_elsewhere() = runTest {
        withOne { computer ->
            turnOn(this, computer)
            val id = id("a")
            val open = NotificationTarget(id, "w1", "c1")
            val answered = NotificationTarget(id, "w1", "c2", isApproval = true)
            val waiting = NotificationTarget(id, "w1", "c3", isApproval = true)
            val otherProject = NotificationTarget(id, "w2", "c4", isApproval = true)
            val finished = NotificationTarget(id, "w1", "c5")
            val otherComputer = NotificationTarget("other", "w1", "c2", isApproval = true)
            val pilot = NotificationTarget(id, "w1", "")
            computer.workspaces = """[{"id":"w1","name":"shop","approval_count":1},{"id":"w2","name":"blog"}]"""
            val chats = computer.summary() + "," + computer.summary(chat = "c2") + "," +
                computer.summary(chat = "c3", more = ""","has_pending_plan":true""")
            computer.answers["GET /api/v1/workspaces/w1/chats"] = ApiResponse(200, """{"active":[$chats]}""")
            notifications.onScreen = listOf(open, answered, waiting, otherProject, finished, otherComputer, pilot)
            restart()
            assertEquals(listOf(open, waiting, finished, otherComputer, pilot), notifications.onScreen)
            app.open(open)
            runCurrent()
            assertEquals("c1", session.openChat?.ref?.chatId)
            assertEquals(listOf(waiting, finished, otherComputer, pilot), notifications.onScreen)
            app.open(pilot)
            runCurrent()
            assertEquals(HomeTab.Pilot, session.tab)
            assertNull(session.openChat)
            assertEquals(listOf(waiting, finished, otherComputer), notifications.onScreen)
        }
    }

    @Test
    fun a_tap_opens_the_chat_on_its_computer() = runTest {
        withOne { _ ->
            paired("b")
            assertTrue(app.isWatching(id("b")))
            assertFalse(app.isWatching(id("a")))
            app.open(NotificationTarget(id("a"), "w2", "c9"))
            runCurrent()
            assertEquals("a", app.selected?.name)
            assertEquals("w2", session.openChat?.ref?.workspaceId)
            app.open(NotificationTarget("gone", "w1", "c1"))
            runCurrent()
            assertEquals("a", app.selected?.name)
        }
    }

    @Test
    fun only_the_known_format_is_read() {
        val message = """{"v":1,"kind":"approval","workspace_id":"w","chat_id":"c","tag":"t","title":"x","later":2}   """
        assertEquals(NotificationTarget("a", "w", "c", isApproval = true), NotificationMessage.parse(message)?.target("a"))
        assertNull(NotificationMessage.parse(message.replace("1", "2")))
        assertNull(NotificationMessage.parse("news"))
    }
}
