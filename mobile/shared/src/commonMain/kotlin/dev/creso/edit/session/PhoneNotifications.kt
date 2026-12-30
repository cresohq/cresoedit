package dev.creso.edit.session

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.creso.edit.api.ApiException
import dev.creso.edit.api.ChatSummary
import dev.creso.edit.api.CompanionApi
import dev.creso.edit.api.CresoJson
import dev.creso.edit.api.Me
import dev.creso.edit.api.NotificationRequest
import dev.creso.edit.api.Workspace
import dev.creso.edit.logic.NotificationKey
import dev.creso.edit.logic.NotificationKeys
import dev.creso.edit.logic.NotificationKinds
import dev.creso.edit.logic.NotificationTarget
import dev.creso.edit.platform.DeviceKind
import dev.creso.edit.platform.KeyValueStore
import dev.creso.edit.platform.Notifications
import dev.creso.edit.platform.Secret
import dev.creso.edit.platform.SecretStore
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.builtins.MapSerializer
import kotlinx.serialization.builtins.serializer
import kotlin.io.encoding.Base64

/** What the user chose for one computer. */
@Serializable
data class NotificationChoice(val on: Boolean = false, val kinds: NotificationKinds = NotificationKinds())

/** Why notifications could not be turned on. */
class NotificationProblem(val computer: String, val text: String, val isBlocked: Boolean = false)

/**
 * Notifications from the paired computers while the app is closed. Each computer that has them on
 * knows an address of this phone and a key. What it does not know yet, because it could not be
 * reached, it is told the next time the app is open.
 */
class PhoneNotifications(
    private val settings: KeyValueStore,
    private val secrets: SecretStore,
    private val phone: Notifications,
    private val device: DeviceKind,
    /** Runs on the main thread for as long as the app lives. */
    private val scope: CoroutineScope,
    private val work: CoroutineDispatcher,
    /** The way to a computer, or `null` when it is not paired any more. */
    private val api: suspend (computer: String) -> CompanionApi?,
) {
    @Serializable
    private data class Stored(
        val showNames: Boolean = false,
        val computers: Map<String, NotificationChoice> = emptyMap(),
        /** Computers the user does not need to be asked about any more. */
        val asked: Set<String> = emptySet(),
        /** Public; phones register with it at Google. */
        val serverKey: String = "",
    )

    private var stored by mutableStateOf(read())

    /** Computers where the user just turned them on and it is not done yet. */
    var turningOn by mutableStateOf<String?>(null)
        private set
    var problem by mutableStateOf<NotificationProblem?>(null)
        private set

    val unavailable: String? get() = phone.unavailable

    /** Whether the lock screen shows the names of chats. */
    val showNames: Boolean get() = stored.showNames

    private val oneAtATime = Mutex()

    /** Where this phone is reached, once it was asked since the start. */
    private var address: String? = null

    /** What the phone shows; only looked at while the app is on the screen. */
    private var shown: List<NotificationTarget> = emptyList()

    /** Whether the user ever turned them on for this computer. */
    fun isKnownTo(computer: String): Boolean = computer in stored.computers

    fun choice(computer: String): NotificationChoice = stored.computers[computer] ?: NotificationChoice()

    /** Whether the user never decided about this computer and was not asked yet. */
    fun mayAsk(computer: String): Boolean = phone.unavailable == null && !isKnownTo(computer) && computer !in stored.asked

    /** The user decided, whatever comes of it: asking twice would be a nuisance. */
    fun asked(computer: String) = store(stored.copy(asked = stored.asked + computer))

    // Settings

    fun turnOn(computer: String): Job = scope.launch {
        asked(computer)
        problem = null
        turningOn = computer
        try {
            problem = oneAtATime.withLock { tryTurnOn(computer) }
        } finally {
            turningOn = null
        }
    }

    private suspend fun tryTurnOn(computer: String): NotificationProblem? {
        phone.unavailable?.let { return NotificationProblem(computer, it) }
        if (!phone.allow()) return NotificationProblem(computer, blocked(device), isBlocked = true)
        val way = api(computer) ?: return NotificationProblem(computer, CompanionApi.NO_ANSWER)
        val choice = choice(computer).copy(on = true)
        return try {
            val address = register(way.notificationKey()) ?: return NotificationProblem(computer, noAddress(device))
            val error = tell(computer, way, address, choice.kinds)
            if (error == null) choose(computer, choice)
            error?.let { NotificationProblem(computer, it) }
        } catch (error: ApiException) {
            forgetKeyUnlessOn(computer)
            NotificationProblem(computer, error.message.orEmpty())
        }
    }

    fun turnOff(computer: String): Job = scope.launch {
        problem = null
        choose(computer, choice(computer).copy(on = false))
        refresh(computer)
    }

    fun setKinds(computer: String, kinds: NotificationKinds): Job = scope.launch {
        choose(computer, choice(computer).copy(kinds = kinds))
        refresh(computer)
    }

    fun showNames(show: Boolean): Job = scope.launch {
        oneAtATime.withLock { if (changeKeys { it.copy(showNames = show) }) store(stored.copy(showNames = show)) }
    }

    /** Whether the system blocks what the user turned on here. */
    suspend fun isBlocked(computer: String): Boolean = choice(computer).on && !phone.isAllowed()

    fun openSettings() = phone.openSettings()

    // Computers

    /** The app came to the screen: tells the computers what they do not know yet. */
    fun appeared(computers: List<String>): Job = scope.launch {
        if (stored.computers.isEmpty()) return@launch
        shown = phone.shown()
        for (computer in computers) refresh(computer)
    }

    /** A computer answered. */
    fun answered(computer: String, me: Me) {
        if (!isKnownTo(computer) && me.notifications?.on != true) return
        scope.launch {
            // The others have the same address, so it is of no use to them either.
            if (refresh(computer, me)) for (other in stored.computers.keys - computer) refresh(other)
        }
    }

    /** The computer does not know this phone any more, and with it the address. */
    fun revoked(computer: String): Job = drop(computer, stored)

    /** The user removed the computer. [isTold]: it knows; otherwise it may go on sending for a while. */
    fun removed(computer: String, isTold: Boolean): Job? {
        val next = stored.copy(computers = stored.computers - computer, asked = stored.asked - computer)
        if (isTold) return drop(computer, next)
        if (!isKnownTo(computer)) return null
        store(next)
        return scope.launch {
            oneAtATime.withLock {
                mute(computer)
                endUnlessNeeded()
            }
        }
    }

    private fun drop(computer: String, next: Stored): Job {
        store(next)
        return scope.launch {
            oneAtATime.withLock {
                val known = sent()
                if (known != null && computer in known) saveSent(known - computer)
                if (keys()?.computers?.contains(computer) != true) return@withLock
                changeKeys { it.copy(computers = it.computers - computer) }
                endUnlessNeeded()
            }
        }
    }

    /** Has [computer] know what the user chose, if it does not. Returns whether the address was lost and is a new one. */
    private suspend fun refresh(computer: String, me: Me? = null): Boolean = oneAtATime.withLock {
        val sent = sent() ?: return false
        val choice = choice(computer)
        try {
            if (!choice.on) {
                if (computer !in sent && me?.notifications?.on != true) return false
                mute(computer)
                endUnlessNeeded()
                (api(computer) ?: return false).turnOffNotifications()
                saveSent(sent - computer)
                changeKeys { it.copy(computers = it.computers - computer) }
                return false
            }
            if (phone.unavailable != null || me != null && me.notifications == null) return false
            // Google or Apple said that the address is gone, or the phone was paired again.
            val isLost = me?.notifications?.on == false
            val known = if (isLost) null else address ?: register(stored.serverKey) ?: return false
            if (known != null && sent[computer] == mark(known, choice.kinds)) return false
            val way = api(computer) ?: return false
            tell(computer, way, known ?: register(way.notificationKey(), isLost = true) ?: return false, choice.kinds)
            isLost
        } catch (_: ApiException) {
            // Not reachable now: it is told the next time.
            false
        }
    }

    /** [isLost]: nothing sent to the address arrives any more. */
    private suspend fun register(serverKey: String, isLost: Boolean = false): String? {
        val before = stored.serverKey
        // An address belongs to the key it was registered with.
        if (isLost || before.isNotEmpty() && before != serverKey) {
            address = null
            phone.unregister(before)
        }
        val next = phone.register(serverKey) ?: return null
        address = next
        if (serverKey != before) store(stored.copy(serverKey = serverKey))
        return next
    }

    /** Gives a computer the address and a key. Returns why this phone could not store the key. */
    private suspend fun tell(computer: String, way: CompanionApi, address: String, kinds: NotificationKinds): String? {
        val sent = sent() ?: return notStored(device)
        val keys = keys() ?: return notStored(device)
        val key = keys.computers[computer]?.key ?: ENCODING.encode(phone.newKey())
        // First here: the first notification may arrive before the answer.
        if (!changeKeys { it.copy(computers = it.computers + (computer to NotificationKey(key))) }) return notStored(device)
        way.turnOnNotifications(NotificationRequest(phone.system, address, key, kinds))
        saveSent(sent + (computer to mark(address, kinds)))
        return null
    }

    private suspend fun forgetKeyUnlessOn(computer: String) {
        if (sent()?.contains(computer) == false) changeKeys { it.copy(computers = it.computers - computer) }
    }

    private suspend fun mute(computer: String) {
        val key = keys()?.computers?.get(computer) ?: return
        if (!key.muted) changeKeys { it.copy(computers = it.computers + (computer to key.copy(muted = true))) }
    }

    /** Without a computer that has them on, nobody may reach this phone. */
    private suspend fun endUnlessNeeded() {
        val keys = keys() ?: return
        if (keys.computers.values.any { !it.muted }) return
        address = null
        // Google may take its time; the computer is told meanwhile.
        val serverKey = stored.serverKey
        scope.launch { phone.unregister(serverKey) }
    }

    // What the phone shows

    /** A notification came while the app is on the screen, about a computer that is not. */
    fun arrived(target: NotificationTarget) {
        shown = shown.filterNot(target::isAbout) + target
    }

    /** The user sees what [target] is about. */
    fun seen(target: NotificationTarget) = clear { it.isAbout(target) }

    /** The chats of a project as they are now: what was answered elsewhere needs nobody any more. */
    fun chatsChanged(computer: String, workspace: String, chats: List<ChatSummary>) = clear { shown ->
        shown.isApproval && shown.computer == computer && shown.workspace == workspace &&
            chats.none { it.chatId == shown.chat && (it.hasPendingPermission || it.hasPendingPlan) }
    }

    fun projectsChanged(computer: String, workspaces: List<Workspace>) = clear { shown ->
        shown.isApproval && shown.computer == computer && workspaces.none { it.id == shown.workspace && it.approvalCount > 0 }
    }

    private fun clear(isDone: (NotificationTarget) -> Boolean) {
        if (shown.isEmpty()) return
        val (done, left) = shown.partition(isDone)
        shown = left
        done.forEach(phone::clear)
    }

    // Storage

    private fun choose(computer: String, choice: NotificationChoice) =
        store(stored.copy(computers = stored.computers + (computer to choice)))

    private fun store(next: Stored) {
        if (next == stored) return
        stored = next
        settings.set(SETTINGS, CresoJson.encodeToString(Stored.serializer(), next))
    }

    private fun read(): Stored = settings.get(SETTINGS)?.let { decode { CresoJson.decodeFromString(Stored.serializer(), it) } } ?: Stored()

    /** `null` while the phone cannot decrypt them. */
    private suspend fun keys(): NotificationKeys? = withContext(work) {
        when (val secret = phone.keys.get(KEYS)) {
            is Secret.Known -> NotificationKeys.parse(secret.value) ?: NotificationKeys(stored.showNames)
            Secret.Gone -> NotificationKeys(stored.showNames)
            Secret.Unreadable -> null
        }
    }

    private suspend fun changeKeys(change: (NotificationKeys) -> NotificationKeys): Boolean {
        val next = change(keys() ?: return false)
        return withContext(work) { phone.keys.set(KEYS, next.toJson()) }
    }

    /** What each computer was told last. The addresses in it are secrets as well. */
    private suspend fun sent(): Map<String, String>? = withContext(work) {
        when (val secret = secrets.get(SENT)) {
            is Secret.Known -> decode { CresoJson.decodeFromString(SENT_JSON, secret.value) } ?: emptyMap()
            Secret.Gone -> emptyMap()
            Secret.Unreadable -> null
        }
    }

    private suspend fun saveSent(sent: Map<String, String>) = withContext(work) {
        secrets.set(SENT, CresoJson.encodeToString(SENT_JSON, sent).takeIf { sent.isNotEmpty() })
    }

    private fun <T> decode(block: () -> T): T? = try {
        block()
    } catch (_: SerializationException) {
        null
    }

    companion object {
        /** Name of the [NotificationKeys] in [Notifications.keys]. */
        const val KEYS = "notifications"
        private const val SETTINGS = "notifications"
        private const val SENT = "notifications_sent"
        private val SENT_JSON = MapSerializer(String.serializer(), String.serializer())
        private val ENCODING = Base64.UrlSafe.withPadding(Base64.PaddingOption.ABSENT)

        fun blocked(device: DeviceKind) = "The ${device.word} does not let CresoEdit show notifications. Allow them in its settings."
        fun noAddress(device: DeviceKind) = "The ${device.word} could not register for notifications. Check its internet connection and try again."
        fun notStored(device: DeviceKind) = "This ${device.word} could not store the key for notifications."

        private fun mark(address: String, kinds: NotificationKinds) = "$address $kinds"
    }
}
