package dev.creso.edit.session

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.creso.edit.api.ApiException
import dev.creso.edit.api.CompanionApi
import dev.creso.edit.api.ComputerOffer
import dev.creso.edit.api.Me
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.Serializable

/** The computer [visitor] has yet to get access to the computer [host]. Both are IDs of the app. */
@Serializable
data class Introduction(val visitor: String, val host: String, val untilSecs: Long)

/** A computer that the computer [via] knows and this phone cannot use yet. */
data class MissingComputer(
    val hostId: String,
    val name: String,
    /** ID of the app. */
    val via: String,
    val deviceLabel: String,
    /** It answered, but does not let this phone in: only its own code helps. */
    val refuses: Boolean = false,
)

/** What [Connections] needs from the app. */
internal interface PairedComputers {
    val computers: List<Computer>
    val isForeground: Boolean

    /** The way to a computer, or `null` when its token is not there or cannot be read. */
    suspend fun api(computer: Computer): CompanionApi?

    /** Pairs with the ticket of [offer] and adds the computer without showing it. */
    suspend fun enter(offer: ComputerOffer, deviceLabel: String): Entered
}

internal enum class Entered { Added, NoAnswer, Refused }

/**
 * Connects the user's devices with each other, where their computers allow it: two computers that
 * were both scanned here, and this phone with the computers that one of them knows.
 *
 * Everything happens when a computer answers or the app appears, with single requests. No device
 * ever gets the token of another one, only one-time tickets made for it.
 */
class Connections internal constructor(
    private val store: ComputerStore,
    private val scope: CoroutineScope,
    private val nowSecs: () -> Long,
    private val paired: PairedComputers,
) {
    private var introductions by mutableStateOf(store.introductions)

    /** Computers the phone will be able to use, or could with their code. */
    var missing by mutableStateOf<List<MissingComputer>>(emptyList())
        private set

    /** Computers that are not connected with each other yet, each two of them once. */
    val apart: List<Pair<Computer, Computer>>
        get() = introductions.map { setOf(it.visitor, it.host) }.distinct().mapNotNull { ids ->
            val both = paired.computers.filter { it.id in ids }
            if (both.size == 2) both[0] to both[1] else null
        }

    /** One thing after the other, so that nothing is asked twice at once. */
    private val one = Mutex()
    private val triedAt = mutableMapOf<Any, Long>()
    private var work: Job? = null

    /** Computers that were just scanned: those they know may come back, too. */
    private val scanned = mutableSetOf<String>()

    /** The user scanned [computer] or entered its code. It may have been removed before. */
    fun pairedByUser(computer: Computer) {
        store.removed -= setOfNotNull(computer.hostId)
        scanned += computer.id
        missing = missing.filter { it.hostId != computer.hostId }
        if (!computer.connects) return
        val until = nowSecs() + WAITS_SECS
        val others = paired.computers.filter { it.id != computer.id && it.connects && !it.revoked && !it.isDemo }
        val new = others.flatMap { listOf(Introduction(computer.id, it.id, until), Introduction(it.id, computer.id, until)) }
        keep(introductions.filter { old -> new.none { it.isLike(old) } } + new)
        new.forEach { triedAt.remove(it.key) }
        goOn()
    }

    /** A computer answered, and may know others. */
    fun answered(id: String, me: Me) {
        val known = me.connect?.computers.orEmpty().filter { it.hostId != me.hostId }
        if (scanned.remove(id)) store.removed -= known.map { it.hostId }.toSet()
        val before = missing.filter { it.via == id }.associateBy { it.hostId }
        val elsewhere = missing.filter { it.via != id }
        val new = known.filter { computer -> isMissing(computer.hostId) && elsewhere.none { it.hostId == computer.hostId } }
            .map { before[it.hostId] ?: MissingComputer(it.hostId, it.name, id, me.deviceLabel) }
        if (new != before.values.toList()) missing = elsewhere + new
        goOn()
    }

    /** The app came to the screen or the phone to another network. */
    fun tryNow() {
        triedAt.clear()
        goOn()
    }

    fun appLeft() {
        work?.cancel()
    }

    /** The user removed [computer]. */
    fun removed(computer: Computer) {
        if (computer.hostId != null) store.removed = (store.removed - computer.hostId) + computer.hostId
        missing = missing.filter { it.via != computer.id }
        keep(introductions.filter { it.visitor != computer.id && it.host != computer.id })
    }

    /** Does what is left to do, each thing once in a while. */
    fun goOn() {
        if (!paired.isForeground || work?.isActive == true) return
        val isDue = introductions.any { isDue(it.key) } || missing.any { !it.refuses && isDue(it.hostId) }
        if (!isDue) return
        work = scope.launch {
            one.withLock {
                // What comes up meanwhile is done as well.
                while (true) {
                    val introduction = introductions.find { isDue(it.key) }
                    val computer = missing.find { !it.refuses && isDue(it.hostId) }
                    when {
                        introduction != null -> {
                            triedAt[introduction.key] = nowSecs()
                            if (!introduce(introduction)) keep(introductions.filter { !it.isLike(introduction) })
                        }
                        computer != null -> {
                            triedAt[computer.hostId] = nowSecs()
                            join(computer)
                        }
                        else -> break
                    }
                }
            }
        }
    }

    private fun isDue(what: Any): Boolean = triedAt[what]?.let { nowSecs() - it !in 0 until AGAIN_SECS } ?: true

    private fun isMissing(hostId: String) = hostId !in store.removed && paired.computers.none { it.hostId == hostId }

    /** Returns whether it has to be tried again. */
    private suspend fun introduce(introduction: Introduction): Boolean {
        val visitor = usable(introduction.visitor) ?: return false
        val host = usable(introduction.host) ?: return false
        if (nowSecs() > introduction.untilSecs) return false
        return try {
            val visitorApi = paired.api(visitor) ?: return true
            // A ticket nobody can take over would only be left behind.
            visitorApi.me()
            // Made with the scan, so its age is the age of the scan.
            val scannedAgo = (nowSecs() - (introduction.untilSecs - WAITS_SECS)).coerceAtLeast(0)
            val ticket = (paired.api(host) ?: return true).ticketFor(visitor.hostId ?: return false, scannedAgo)
            val offer = ComputerOffer(
                ticket.hostId, ticket.hostName,
                listOfNotNull(host.address.takeUnless { host.isSmart }, ticket.address).distinct(),
                ticket.ticket, ticket.invitation, scannedAgo,
            )
            !visitorApi.offer(offer).connected
        } catch (error: ApiException) {
            // One of them does not want it. Everything else may be different later.
            error.status != FORBIDDEN
        }
    }

    private fun usable(id: String): Computer? = paired.computers.find { it.id == id && it.connects && !it.revoked }

    private suspend fun join(computer: MissingComputer) {
        val via = paired.computers.find { it.id == computer.via && !it.revoked }
        if (via == null || !isMissing(computer.hostId)) {
            missing = missing - computer
            return
        }
        val entered = try {
            paired.enter((paired.api(via) ?: return).join(computer.hostId), computer.deviceLabel)
        } catch (error: ApiException) {
            when (error.status) {
                FORBIDDEN, GONE -> Entered.Added
                CONFLICT -> Entered.Refused
                else -> Entered.NoAnswer
            }
        }
        when (entered) {
            Entered.Added -> missing = missing.filter { it.hostId != computer.hostId }
            Entered.NoAnswer -> Unit
            Entered.Refused -> missing = missing.map { if (it == computer) it.copy(refuses = true) else it }
        }
    }

    private fun keep(next: List<Introduction>) {
        if (next == introductions) return
        introductions = next
        store.introductions = next
    }

    private val Introduction.key: Any get() = visitor to host

    private fun Introduction.isLike(other: Introduction) = key == other.key

    companion object {
        /** A computer may be away for a while, but not forever. */
        const val WAITS_SECS = 30L * 24 * 60 * 60
        const val AGAIN_SECS = 30L
        private const val FORBIDDEN = 403
        private const val GONE = 404
        private const val CONFLICT = 409
    }
}
