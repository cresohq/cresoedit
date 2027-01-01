package dev.creso.edit.session

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.creso.edit.api.ApiException
import dev.creso.edit.api.CompanionApi
import dev.creso.edit.api.ComputerOffer
import dev.creso.edit.api.Me
import dev.creso.edit.api.Transport
import dev.creso.edit.live.ChatRef
import dev.creso.edit.live.LinkStatus
import dev.creso.edit.logic.Address
import dev.creso.edit.logic.ConnectionPath
import dev.creso.edit.logic.NotificationTarget
import dev.creso.edit.logic.Times
import dev.creso.edit.platform.DeviceKind
import dev.creso.edit.platform.Platform
import dev.creso.edit.platform.Secret
import dev.creso.edit.platform.SmartConnect
import dev.creso.edit.platform.SmartPairing
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.time.Duration.Companion.seconds
import kotlin.uuid.ExperimentalUuidApi
import kotlin.uuid.Uuid

/** Why pairing failed. */
class PairingProblem(val text: String, val needsLocalNetwork: Boolean = false)

/**
 * The whole app without its screens: the paired computers and which one is shown. Only that one
 * is connected, and only while the app is in the foreground. A Live call has a connection of its
 * own and goes on in the background.
 */
class AppController(
    val platform: Platform,
    /** Runs on the main thread for as long as the app lives. */
    private val scope: CoroutineScope,
    private val work: CoroutineDispatcher,
    val times: Times,
    /** The way to an address with a token; `demo://…` leads into the demo. */
    private val transport: (address: String, token: String?) -> Transport,
) {
    private val store = ComputerStore(platform.settings, platform.secrets)
    val toasts = Toasts()
    val appearance = Appearances(platform.settings)
    val updates = AppUpdates(platform.settings, platform.updatableVersion, times::nowSecs) { transport(AppUpdates.GITHUB_API, null) }
    val reading = ReadingAloud(platform.replyAudio, scope, toasts, platform.settings)
    val texts = TextActions(platform.clipboard, platform.sharing, toasts, platform.device)
    val incoming = IncomingShares(scope, toasts)
    val notifications = PhoneNotifications(platform.settings, platform.secrets, platform.notifications, platform.device, scope, work) { id ->
        val address = computers.find { it.id == id && !it.revoked }?.address
        val token = address?.let { withContext(work) { store.token(id) } }
        if (address != null && token is Secret.Known) api(address, token.value) else null
    }
    val calls = Calls(platform, scope, onOpen = ::callStarts)
    val dictation = Dictation(platform.dictationAudio, scope, toasts, { isForeground }, { calls.isRunning }, reading::silence)
    private val spoken =
        SpokenReplies(reading, appearance, times, { isForeground }, { dictation.isRecording || calls.isRunning })

    /** Whether the user listens or talks, so that the screen may not turn off by itself. */
    val keepsScreenOn: Boolean get() = calls.isRunning || reading.current != null || dictation.isRecording

    var computers by mutableStateOf(store.load())
        private set
    var selectedId by mutableStateOf(store.selected?.takeIf { id -> computers.any { it.id == id } } ?: computers.firstOrNull()?.id)
        private set
    val selected: Computer? get() = computers.find { it.id == selectedId }

    val ways = Ways(platform.smartConnect, scope) { renewed ->
        val computer = computers.find { it.address == renewed.address && !it.revoked }
        if (computer != null && !withContext(work) { store.saveToken(computer.id, renewed.access) }) {
            toasts.error("The ${platform.device.word} could not store how ${computer.name} is reached.")
        }
    }

    /** Session of the selected computer; `null` for a moment while its token is read. */
    var session by mutableStateOf<ComputerSession?>(null)
        private set

    /** Last known status of the computers that are not shown. */
    private val otherStatuses = mutableStateMapOf<String, ComputerStatus>()

    /** Whether the app is on screen. Nothing may repeat by itself while it is not. */
    var isForeground by mutableStateOf(false)
        private set

    /** What the notification is about that the user tapped, until the screens make room and [open] it. */
    var tapped by mutableStateOf<NotificationTarget?>(null)
    private val sessions = mutableMapOf<String, ComputerSession>()
    val connections = Connections(store, scope, times::nowSecs, object : PairedComputers {
        override val computers get() = this@AppController.computers
        override val isForeground get() = this@AppController.isForeground
        override suspend fun api(computer: Computer) =
            (withContext(work) { store.token(computer.id) } as? Secret.Known)?.let { api(computer.address, it.value) }
        override suspend fun enter(offer: ComputerOffer, deviceLabel: String) = this@AppController.enter(offer, deviceLabel)
    })
    private var opening: Job? = null
    private var watchingNetwork: Job? = null
    private var askedForLocalNetwork = false

    /** The phone could not decrypt the token of the selected computer; trying again may help. */
    private var tokenUnreadable by mutableStateOf(false)

    init {
        showSelected()
    }

    fun status(computer: Computer): ComputerStatus = when {
        computer.revoked -> ComputerStatus.Revoked
        computer.id == selectedId && tokenUnreadable -> ComputerStatus.NotReachable
        computer.id != selectedId -> otherStatuses[computer.id] ?: ComputerStatus.Unknown
        else -> when (session?.link) {
            LinkStatus.Connected -> ComputerStatus.Connected
            LinkStatus.NotReachable -> ComputerStatus.NotReachable
            LinkStatus.Connecting, null -> ComputerStatus.Connecting
        }
    }

    /** The way the data to a computer takes, with Smart Connect. What is wrong with the connection comes first. */
    fun way(computer: Computer): ConnectionPath? =
        if (status(computer) == ComputerStatus.Connected) ways.to(computer) else null

    /** The app came to the screen or left it. Nothing runs while it is away. */
    fun visibilityChanged(visible: Boolean) {
        isForeground = visible
        watchingNetwork?.cancel()
        if (visible) {
            // An attempt from before the change may hang until it times out.
            watchingNetwork = scope.launch {
                platform.networkChanges.collect {
                    ways.networkChanged()
                    session?.retry()
                    connections.tryNow()
                }
            }
            if (session == null && opening?.isActive != true) showSelected() else connect()
            scope.launch { updates.checkIfDue() }
            tellWhatIsOpen()
            connections.tryNow()
        } else {
            connections.appLeft()
            dictation.appLeft()
            chatLeft()
            session?.disconnect()
            savePlace()
        }
    }

    /** Tells computers what they missed while they could not be reached. */
    private fun tellWhatIsOpen() {
        for (computer in store.leaving) scope.launch { leave(computer) }
        scope.launch {
            notifications.appeared(computers.filter { !it.isDemo && !it.revoked }.map { it.id }).join()
            val opened = session ?: return@launch
            val chat = opened.openChat?.ref
            when {
                chat != null -> seen(chat.workspaceId, chat.chatId)
                opened.tab == HomeTab.Pilot -> opened.selectedWorkspace?.let { seen(it, "") }
            }
        }
    }

    // Notifications

    /** Whether the app itself shows what happens on this computer. */
    fun isWatching(computer: String): Boolean =
        isForeground && computer == selectedId && session?.link == LinkStatus.Connected

    /** The computer the user still has to decide about: whether it may send notifications to this phone. */
    val asksForNotifications: Computer?
        get() = selected?.takeIf {
            !it.isDemo && !it.revoked && session?.me?.notifications != null && notifications.mayAsk(it.id)
        }

    /** The answer to [asksForNotifications]. */
    fun decideNotifications(computer: String, on: Boolean) {
        if (!on) return notifications.asked(computer)
        scope.launch {
            notifications.turnOn(computer).join()
            notifications.problem?.takeIf { it.computer == computer }?.let { toasts.error("Notifications are still off. ${it.text}") }
        }
    }

    /** Shows what a notification is about. */
    fun open(target: NotificationTarget) {
        tapped = null
        if (computers.none { it.id == target.computer }) return
        select(target.computer)
        scope.launch {
            opening?.join()
            val opened = session?.takeIf { selectedId == target.computer } ?: return@launch
            if (target.chat.isEmpty()) opened.openPilot(target.workspace) else opened.openChat(ChatRef(target.workspace, target.chat))
        }
    }

    private fun seen(workspace: String, chat: String) {
        val computer = selectedId ?: return
        notifications.seen(NotificationTarget(computer, workspace, chat))
    }

    // Computers

    fun select(id: String) {
        if (id == selectedId) return
        reading.stop()
        savePlace()
        session?.disconnect()
        selectedId?.let(calls::endFor)
        selectedId = id
        store.selected = id
        showSelected()
    }

    fun rename(id: String, name: String) = change(id) { it.copy(customName = name.trim().ifEmpty { null }) }

    /** Forgets a computer and, when it answers, removes this device from its list. */
    fun remove(id: String) {
        val computer = computers.find { it.id == id } ?: return
        sessions.remove(id)?.let {
            it.disconnect()
            spoken.forget(it)
        }
        otherStatuses.remove(id)
        calls.forget(id)
        ways.forget(computer)
        computers = computers.filter { it.id != id }
        store.save(computers)
        connections.removed(computer)
        Place.save(platform.settings, id, null)
        if (selectedId == id) {
            reading.stop()
            session = null
            selectedId = computers.firstOrNull()?.id
            store.selected = selectedId
            showSelected()
        }
        if (computer.isDemo) return
        // Until the computer answered, it may still send notifications to this phone.
        if (notifications.isKnownTo(id) && !computer.revoked) store.leaving += computer
        notifications.removed(id, isTold = computer.revoked)
        scope.launch { leave(computer) }
    }

    /** Removes this device from the list of a computer that was removed here. */
    private suspend fun leave(computer: Computer) {
        val token = withContext(work) { store.token(computer.id) }
        // The phone cannot decrypt it now.
        if (token is Secret.Unreadable && computer in store.leaving) return
        val isTold = token !is Secret.Known || computer.revoked || logout(computer.address, token.value)
        if (!isTold && computer in store.leaving) return
        withContext(work) { store.saveToken(computer.id, null) }
        store.leaving -= computer
        notifications.removed(computer.id, isTold = true)
    }

    /** Returns whether the computer answered. Otherwise the device stays in its list. */
    private suspend fun logout(address: String, token: String): Boolean {
        val smart = platform.smartConnect
        if (smart != null && address.startsWith(SmartConnect.SCHEME)) return smart.signOut(token)
        return try {
            api(address, token).logout()
            true
        } catch (error: ApiException) {
            error.status == 401
        }
    }

    /** Asks every computer that is not shown whether it answers, again and again until cancelled. */
    suspend fun watchOthers() = coroutineScope {
        launch {
            while (true) {
                connections.goOn()
                delay(CHECK_AGAIN)
            }
        }
        for (id in computers.map { it.id }) launch {
            while (true) {
                val computer = computers.find { it.id == id }
                if (computer == null || computer.id == selectedId || computer.revoked) break
                check(computer)
                delay(CHECK_AGAIN)
            }
        }
    }

    private suspend fun check(computer: Computer) {
        // Later checks keep the last answer on screen until they know better.
        if (computer.id !in otherStatuses) otherStatuses[computer.id] = ComputerStatus.Connecting
        val token = if (computer.isDemo) null else withContext(work) { store.token(computer.id) }
        if (token is Secret.Unreadable) {
            otherStatuses[computer.id] = ComputerStatus.NotReachable
            return
        }
        otherStatuses[computer.id] = try {
            val me = api(computer.address, (token as? Secret.Known)?.value).me()
            showMe(computer.id, me)
            ComputerStatus.Connected
        } catch (error: ApiException) {
            // It may have been paired again meanwhile, and this was the token from before.
            if (error.status == 401 && withContext(work) { store.token(computer.id) } == token) markRevoked(computer.id)
            ComputerStatus.NotReachable
        }
    }

    fun retry() {
        askedForLocalNetwork = false
        if (session == null) {
            showSelected()
            return
        }
        connect()
        session?.retry()
    }

    /** Pairs the computer at [address] with a one-time code. Returns the problem, or `null`. */
    suspend fun pair(address: String, code: String, deviceName: String): PairingProblem? {
        val smart = platform.smartConnect
        if (smart?.relayOf(address) != null) {
            // Without it, only the relay is left.
            allowLocalNetwork()
            return scope.async { pairInvited(smart, address.trim(), deviceName.trim().ifEmpty { platform.deviceName }) }.await()
        }
        val target = Address.normalize(address)
            ?: return PairingProblem("Enter the address from Settings → Remote, for example 192.168.1.20.")
        if (code.isBlank()) return PairingProblem("Enter the one-time code from Settings → Remote.")
        if (!platform.allowsHttpEverywhere && !Address.isAllowedOnIos(target)) return PairingProblem(httpsNeeded(platform.device))
        if (Address.isLocalAddress(target) && !allowLocalNetwork()) {
            return PairingProblem(LOCAL_NETWORK_NEEDED, needsLocalNetwork = true)
        }
        // The code works once: leaving the screen must not end this halfway.
        return scope.async { pairWith(target, code.trim(), deviceName.trim().ifEmpty { platform.deviceName }) }.await()
    }

    private suspend fun pairInvited(smart: SmartConnect, invitation: String, deviceName: String): PairingProblem? {
        val clientId = withContext(work) { store.clientId(::newId) }
        val paired = when (val result = smart.pair(invitation, deviceName, clientId)) {
            is SmartPairing.Paired -> result
            SmartPairing.Problem.Damaged -> return PairingProblem("The invitation is not complete. Copy it again on the computer.")
            SmartPairing.Problem.Used ->
                return PairingProblem("The invitation was used or ran out. Get a new one in Settings → Remote.")
            SmartPairing.Problem.TooOften -> return PairingProblem("The computer blocks further attempts for a while. Try again later.")
            SmartPairing.Problem.NotUnderstood ->
                return PairingProblem("The computer gave an answer this app does not understand. Update both.")
            SmartPairing.Problem.NotReachable ->
                return PairingProblem("No answer from the computer of this invitation, neither directly nor through the relay.")
        }
        // The first connection may renew the new access in the store, so the one from before is read now.
        val old = computers.find { it.address == paired.address }?.let { known -> withContext(work) { store.token(known.id) } }
        // The first use of the new access ends the old one, which is not the end of the pairing.
        val left = known(paired.address, paired.hostId)?.also(::leaveSession)
        val me = try {
            api(paired.address, paired.access).me()
        } catch (_: ApiException) {
            // The name and the theme follow with the connection.
            null
        }
        val added = add(paired.address, paired.access, old) {
            it.copy(hostId = paired.hostId ?: it.hostId, connects = paired.connects).with(me)
        }
        if (added != null) {
            if (selectedId == added.id) showSelected() else select(added.id)
            connections.pairedByUser(added)
            return null
        }
        smart.forget(paired.address)
        smart.signOut(paired.access)
        if (left != null && left.id == selectedId) showSelected()
        return PairingProblem("This ${platform.device.word} could not store the access token.")
    }

    private suspend fun pairWith(target: String, code: String, deviceName: String): PairingProblem? {
        var left: Computer? = null
        try {
            val paired = api(target, null).pair(code, deviceName, withContext(work) { store.clientId(::newId) })
            val token = paired.token
            // The first use of the new token ends the old one, and the session must not take that
            // for the end of the pairing.
            left = known(target, paired.hostId)?.also(::leaveSession)
            // Without an answer to this, the name and the theme follow with the connection.
            val me = try {
                api(target, token).me()
            } catch (error: ApiException) {
                if (error.status == 401) throw error
                null
            }
            val added = add(target, token) { it.copy(hostId = paired.hostId, connects = paired.connects).with(me) }
            if (added != null) {
                if (selectedId == added.id) showSelected() else select(added.id)
                left = null
                connections.pairedByUser(added)
                return null
            }
            logout(target, token)
            return PairingProblem("This ${platform.device.word} could not store the access token.")
        } catch (error: ApiException) {
            if (error.status != null) return PairingProblem(error.message.orEmpty())
            // Some addresses lead into the local network without looking like it.
            if (!platform.localNetwork.isGranted) {
                platform.localNetwork.request()
                return PairingProblem(LOCAL_NETWORK_NEEDED, needsLocalNetwork = true)
            }
            val noAnswer = "No answer from $target. The ${platform.device.word} and the computer must be in the same network, " +
                "and Remote Companion must be turned on."
            // The question of the system may even have interrupted this first attempt.
            val mayBeBlocked = !platform.localNetwork.isCertain
            return PairingProblem(if (mayBeBlocked) "$noAnswer ${mayBeBlocked(platform.device)}" else noAnswer, needsLocalNetwork = mayBeBlocked)
        } finally {
            // It goes on with what it had.
            if (left != null && left.id == selectedId) showSelected()
        }
    }

    /** The computer that answers at [address] and calls itself [hostId], if it is paired already. */
    private fun known(address: String, hostId: String?): Computer? =
        // The address of an invitation is the identity of the computer.
        computers.find { it.isSmart && it.address == address }
            ?: computers.find { it.hostId != null && it.hostId == hostId }
            // Another computer may have got the address of one that is away.
            ?: computers.find { it.address == address && (it.revoked || it.hostId == null || hostId == null) }

    /** Ends the session with a computer, but keeps its drafts. */
    private fun leaveSession(computer: Computer) {
        val open = sessions.remove(computer.id) ?: return
        open.disconnect()
        spoken.forget(open)
        savePlace(computer.id, open)
    }

    /** Pairs with a computer that another one knows, by the one-time ticket in [offer]. */
    private suspend fun enter(offer: ComputerOffer, deviceLabel: String): Entered {
        // One that was paired before computers had an ID may be the same.
        computers.filter { it.hostId == null && !it.isDemo && !it.revoked }.forEach { check(it) }
        if (computers.any { it.hostId == offer.hostId }) return Entered.Added
        val clientId = withContext(work) { store.clientId(::newId) } ?: return Entered.NoAnswer
        var entered = enterInvited(offer, deviceLabel, clientId)
        if (entered == Entered.Added) return entered
        for (address in offer.addresses.mapNotNull(Address::normalize).distinct()) {
            if (!platform.allowsHttpEverywhere && !Address.isAllowedOnIos(address)) continue
            if (Address.isLocalAddress(address) && !platform.localNetwork.isGranted) {
                entered = Entered.NoAnswer
                continue
            }
            try {
                // The ticket works once, so this may not end halfway.
                val added = withContext(NonCancellable) {
                    val paired = api(address, null).pair(offer.ticket, deviceLabel, clientId)
                    val known = if (paired.hostId == offer.hostId) {
                        add(address, paired.token) {
                            val name = it.hostName.ifEmpty { offer.name }
                            it.copy(hostName = name, hostId = paired.hostId, connects = paired.connects)
                        }
                    } else {
                        null
                    }
                    if (known == null) logout(address, paired.token)
                    // It was only waiting for its access.
                    if (known != null && known.id == selectedId) showSelected()
                    known != null
                }
                return if (added) Entered.Added else Entered.NoAnswer
            } catch (error: ApiException) {
                // Another device may have this address now.
                if (error.isUnanswered) entered = Entered.NoAnswer
            }
        }
        return entered
    }

    /** The same with Smart Connect. Unless it is added, an address may still help. */
    private suspend fun enterInvited(offer: ComputerOffer, deviceLabel: String, clientId: String): Entered {
        val smart = platform.smartConnect ?: return Entered.Refused
        val invitation = offer.invitation ?: return Entered.Refused
        // The ticket works once, so this may not end halfway.
        return withContext(NonCancellable) {
            val paired = when (val answer = smart.pair(invitation, deviceLabel, clientId)) {
                is SmartPairing.Paired -> answer
                SmartPairing.Problem.NotReachable, SmartPairing.Problem.TooOften -> return@withContext Entered.NoAnswer
                else -> return@withContext Entered.Refused
            }
            val known = if (paired.hostId == offer.hostId) {
                add(paired.address, paired.access) {
                    it.copy(hostName = it.hostName.ifEmpty { offer.name }, hostId = paired.hostId, connects = paired.connects)
                }
            } else {
                null
            }
            if (known == null) {
                smart.forget(paired.address)
                smart.signOut(paired.access)
                return@withContext Entered.NoAnswer
            }
            if (known.id == selectedId) showSelected()
            Entered.Added
        }
    }

    /** Adds the sample computer and shows it. */
    fun openDemo() {
        val demo = computers.find { it.isDemo }
            ?: Computer(newId(), Computer.DEMO_ADDRESS, "Demo Computer").also(::store)
        select(demo.id)
    }

    /**
     * Stores a paired computer; a known one gets the new token and address. Returns `null` when the
     * token could not be stored. [before] is the token it had, if the new one may be stored already.
     */
    private suspend fun add(
        address: String,
        token: String,
        before: Secret? = null,
        told: (Computer) -> Computer,
    ): Computer? {
        val new = told(Computer(newId(), address))
        val known = known(address, new.hostId)
        val computer = if (known == null) new else told(known.copy(address = address, revoked = false))
        val old = before ?: withContext(work) { store.token(computer.id) }
        if (!withContext(work) { store.saveToken(computer.id, token) }) return null
        if (known != null) {
            if (!known.revoked && old is Secret.Known) scope.launch { logout(known.address, old.value) }
            leaveSession(known)
            if (known.address != address) ways.forget(known)
        }
        store(computer)
        return computer
    }

    private fun store(computer: Computer) {
        computers = if (computers.any { it.id == computer.id }) {
            computers.map { if (it.id == computer.id) computer else it }
        } else {
            computers + computer
        }
        store.save(computers)
    }

    private fun change(id: String, change: (Computer) -> Computer) {
        val computer = computers.find { it.id == id } ?: return
        val next = change(computer)
        if (next != computer) store(next)
    }

    private fun Computer.with(me: Me?): Computer = if (me == null) this else copy(
        hostName = me.hostName.ifEmpty { hostName },
        theme = me.hostTheme ?: theme,
        hostId = me.hostId ?: hostId,
        connects = me.connect != null,
    )

    private fun showMe(id: String, me: Me) {
        change(id) { it.with(me) }
        computers.find { it.id == id }?.let(ways::answered)
        notifications.answered(id, me)
        connections.answered(id, me)
    }

    private fun markRevoked(id: String) {
        calls.endFor(id)
        computers.find { it.id == id }?.let(ways::forget)
        change(id) { it.copy(revoked = true) }
        notifications.revoked(id)
        scope.launch(work) { store.saveToken(id, null) }
    }

    // Connection

    /** Nothing sounds or listens for a chat that is not on screen. */
    private fun chatLeft() {
        dictation.chatLeft()
        reading.pause()
        spoken.left()
    }

    private fun callStarts() {
        dictation.interrupt(Dictation.CALLED)
        reading.stop()
    }

    private fun showSelected() {
        chatLeft()
        opening?.cancel()
        tokenUnreadable = false
        val computer = selected
        session = computer?.let { sessions[it.id] }
        if (computer == null || computer.revoked) return
        if (session != null) {
            connect()
            return
        }
        opening = scope.launch {
            val token = if (computer.isDemo) null else withContext(work) { store.token(computer.id) }
            when (token) {
                is Secret.Gone -> {
                    // The phone was reset or the key is gone: only pairing again helps.
                    markRevoked(computer.id)
                    return@launch
                }
                is Secret.Unreadable -> {
                    tokenUnreadable = true
                    toasts.error("The ${platform.device.word} could not decrypt the access to ${computer.name}. Try again.")
                    return@launch
                }
                is Secret.Known, null -> session = newSession(computer, token?.value)
            }
            connect()
        }
    }

    private fun newSession(computer: Computer, token: String?): ComputerSession {
        val way = transport(computer.address, token)
        var own: ComputerSession? = null
        val environment = SessionEnvironment(
            scope = scope,
            work = work,
            times = times,
            toasts = toasts,
            spoken = spoken,
            onChatLeft = ::chatLeft,
            onMe = { showMe(computer.id, it) },
            onRevoked = revoked@{
                // One that was left behind knows nothing of the new access.
                if (own == null || sessions[computer.id] !== own) return@revoked
                // Drafts are still there after pairing again.
                sessions.remove(computer.id)?.let {
                    savePlace(computer.id, it)
                    spoken.forget(it)
                }
                markRevoked(computer.id)
            },
            onSeen = { workspace, chat -> if (isForeground) seen(workspace, chat?.chatId.orEmpty()) },
            onChats = { workspace, chats -> notifications.chatsChanged(computer.id, workspace, chats) },
            onProjects = { notifications.projectsChanged(computer.id, it) },
        )
        val opened = ComputerSession(CompanionApi(way, work), way::openLive, environment, way::openCall)
        own = opened
        sessions[computer.id] = opened
        Place.load(platform.settings, computer.id)?.restoreInto(opened, times.nowSecs())
        return opened
    }

    private fun connect() {
        val current = session ?: return
        val address = selected?.address ?: return
        if (!isForeground) return
        if (platform.localNetwork.isGranted || askedForLocalNetwork || !Address.isLocalAddress(address)) {
            current.connect()
            return
        }
        scope.launch {
            allowLocalNetwork()
            if (isForeground && session === current) current.connect()
        }
    }

    private suspend fun allowLocalNetwork(): Boolean {
        if (platform.localNetwork.isGranted) return true
        askedForLocalNetwork = true
        return platform.localNetwork.request()
    }

    private fun savePlace() {
        val id = selectedId ?: return
        session?.takeIf { !it.revoked }?.let { savePlace(id, it) }
    }

    private fun savePlace(id: String, session: ComputerSession) =
        Place.save(platform.settings, id, Place.of(session, times.nowSecs()))

    private fun api(address: String, token: String?) = CompanionApi(transport(address, token), work)

    companion object {
        internal val CHECK_AGAIN = 5.seconds

        const val LOCAL_NETWORK_NEEDED =
            "The system blocks access to your local network. Allow it for CresoEdit to reach your computer."

        fun mayBeBlocked(device: DeviceKind) =
            "If the ${device.word} asked about your local network, allow it and connect again, or allow it in its settings."

        /** Only for systems that do not allow HTTP everywhere. */
        fun httpsNeeded(device: DeviceKind) =
            "The ${device.model} only allows http:// in your local network. For a VPN or the internet, use an https:// address."

        @OptIn(ExperimentalUuidApi::class)
        private fun newId(): String = Uuid.random().toString()
    }
}
