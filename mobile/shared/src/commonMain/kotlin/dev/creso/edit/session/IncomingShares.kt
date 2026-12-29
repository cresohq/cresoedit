package dev.creso.edit.session

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.creso.edit.api.ApiException
import dev.creso.edit.api.ChatSummary
import dev.creso.edit.api.CreateChatRequest
import dev.creso.edit.live.ChatRef
import dev.creso.edit.logic.AttachedImage
import dev.creso.edit.logic.ImageLimits
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.time.Duration.Companion.seconds

/** What another app shared, until it is in the message field of a chat. */
class SharedContent {
    var text by mutableStateOf("")
        internal set
    val images = mutableStateListOf<AttachedImage>()

    /** Why something is missing, or why a chat cannot take it. */
    var problem by mutableStateOf<String?>(null)
        internal set

    /** How many shares still have images to read. */
    internal var reading by mutableIntStateOf(0)
    val isReading: Boolean get() = reading > 0

    /** A new chat for it was asked for and has not opened yet. */
    var isStarting by mutableStateOf(false)
        internal set

    val isEmpty: Boolean get() = text.isEmpty() && images.isEmpty()
}

/**
 * Takes what other apps share and puts it into the message field of the chat the user picks. It
 * never sends anything. The content is only in memory, and nothing in it can be trusted.
 */
class IncomingShares(private val scope: CoroutineScope, private val toasts: Toasts) {
    /** `null` while nothing waits for a chat. */
    var current by mutableStateOf<SharedContent?>(null)
        private set

    /**
     * Takes [text] and [pictures] from another app. Each picture is read when it is its turn and
     * gives `null` when it is none. What was shared before and still waits is kept. [onRead] is
     * called when no picture is read any more, also after [cancel].
     */
    fun receive(text: String, pictures: List<suspend () -> AttachedImage?> = emptyList(), onRead: () -> Unit = {}) {
        val shared = current ?: SharedContent().also { current = it }
        val problems = mutableListOf<String>()
        val joined = joinDraft(shared.text, text.trim())
        if (joined.length <= MAX_TEXT) shared.text = joined else problems += TEXT_TOO_LONG
        shared.reading += 1
        scope.launch {
            var unreadable = false
            var tooMany = pictures.size > ImageLimits.MAX_IMAGES
            for (picture in pictures.take(ImageLimits.MAX_IMAGES)) {
                // Cancelled: the rest is not wanted any more.
                if (current !== shared) break
                val image = picture()
                when {
                    image == null -> unreadable = true
                    shared.images.size < ImageLimits.MAX_IMAGES -> shared.images += image
                    else -> tooMany = true
                }
            }
            onRead()
            shared.reading -= 1
            if (current !== shared) return@launch
            if (unreadable) problems += ImageLimits.UNREADABLE
            if (tooMany) problems += TOO_MANY
            if (shared.isEmpty && !shared.isReading) {
                current = null
                toasts.error(problems.joinToString(" ").ifEmpty { NOTHING })
            } else if (problems.isNotEmpty()) {
                shared.problem = problems.joinToString(" ")
            }
        }
    }

    /** Drops the content. */
    fun cancel() {
        current = null
    }

    /** Leaves out one picture; without anything left there is nothing to share. */
    fun remove(image: AttachedImage) {
        val shared = current ?: return
        shared.images.remove(image)
        shared.problem = null
        if (shared.isEmpty && !shared.isReading) cancel()
    }

    /** Asks the computer whether [ref] can take the content. If not, [SharedContent.problem] says why. */
    suspend fun fits(session: ComputerSession, ref: ChatRef): Boolean {
        val shared = current ?: return false
        shared.problem = null
        val problem = try {
            val head = session.chatHead(ref)
            when {
                head.summary.archived -> ARCHIVED
                shared.images.isEmpty() -> null
                head.supportsImages == false -> NO_IMAGES
                else -> ImageLimits.problem(session.composer(ref).images, shared.images)
            }
        } catch (error: ApiException) {
            if (error.status == 401) session.markRevoked()
            error.message.orEmpty()
        }
        shared.problem = problem
        return problem == null
    }

    /** Opens the chat with the content in its message field, after the draft. Otherwise nothing changes. */
    fun deliver(session: ComputerSession, ref: ChatRef): Boolean {
        val shared = current ?: return false
        shared.problem = session.composer(ref).add(shared.text, shared.images)
        if (shared.problem != null) return false
        session.openChat(ref)
        shared.text = ""
        shared.images.clear()
        // Something shared meanwhile is still being read and needs a chat of its own.
        if (!shared.isReading) current = null
        return true
    }

    /**
     * Starts a chat without a message and delivers the content when it has opened. [onCreated] is
     * called when the computer took the request.
     */
    fun startChat(session: ComputerSession, workspace: String, request: CreateChatRequest, onCreated: () -> Unit) {
        val shared = current ?: return
        if (shared.isStarting) return
        // Known before there is a chat, so that none is created in vain.
        shared.problem = ImageLimits.problem(emptyList(), shared.images)
        if (shared.problem != null) return
        shared.isStarting = true
        scope.launch {
            val ref = open(shared, session, workspace, request, onCreated)
            // Without a chat, and when it cannot take the content, the user chooses again.
            if (current === shared && ref != null && fits(session, ref) && current === shared) deliver(session, ref)
            shared.isStarting = false
        }
    }

    /** Creates a chat and waits until it is open; `null` when that failed. */
    private suspend fun open(
        shared: SharedContent,
        session: ComputerSession,
        workspace: String,
        request: CreateChatRequest,
        onCreated: () -> Unit,
    ): ChatRef? {
        val opened = CompletableDeferred<ChatRef>()
        val onOpened: (ChatRef) -> Unit = { opened.complete(it) }
        if (!ChatActions(session).create(workspace, request.copy(initialPrompt = null), onOpened)) return null
        onCreated()
        val ref = withTimeoutOrNull(OPENS_WITHIN) { opened.await() }
        if (ref == null) {
            // One that somebody else starts later must not open here.
            if (session.openNextChat?.onOpened === onOpened) session.openNextChat = null
            shared.problem = NOT_OPENED
        }
        return ref
    }

    companion object {
        /** More would make the message field slow, and an agent reads long texts better from a file. */
        const val MAX_TEXT = 100_000
        internal val OPENS_WITHIN = 20.seconds

        const val NOTHING = "CresoEdit can only take text and images from other apps."
        const val TEXT_TOO_LONG = "The shared text is too long for a message."
        const val TOO_MANY = "A message can have at most ${ImageLimits.MAX_IMAGES} images. The others were left out."
        const val ARCHIVED = "This chat is archived now. Choose another one."
        const val NO_IMAGES = "${ImageLimits.UNSUPPORTED} Choose another chat, or remove the images."
        const val NOT_OPENED = "The new chat did not open yet. Choose it here as soon as it is in the list."

        /** The chats to choose from, the most recent ones first. */
        fun targets(chats: List<ChatSummary>): List<ChatSummary> = chats.sortedByDescending { it.updatedAtSecs }
    }
}
