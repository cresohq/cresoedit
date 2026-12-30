package dev.creso.edit.session

import dev.creso.edit.api.ApiException
import dev.creso.edit.api.ChatSummary
import dev.creso.edit.api.CreateChatRequest
import dev.creso.edit.api.EditPromptRequest
import dev.creso.edit.api.InlineImage
import dev.creso.edit.api.PermissionAnswer
import dev.creso.edit.api.PlanAnswer
import dev.creso.edit.api.SchedulePromptRequest
import dev.creso.edit.api.SendPromptRequest
import dev.creso.edit.api.SetOptionRequest
import dev.creso.edit.api.SetupAnswer
import dev.creso.edit.api.SwitchAccountRequest
import dev.creso.edit.live.ChatRef
import dev.creso.edit.logic.AttachedImage
import dev.creso.edit.logic.ImageLimits
import dev.creso.edit.logic.SendGuard
import dev.creso.edit.logic.SentMessage
import dev.creso.edit.logic.sendBlockedReason
import dev.creso.edit.platform.PickedImages
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import kotlin.io.encoding.Base64

/** Everything the user can do with chats. Failures are shown as toasts, except where noted. */
class ChatActions(private val session: ComputerSession) {
    private val api get() = session.api
    private val env get() = session.env
    private val toasts get() = env.toasts

    // Sending

    /** Attaches the pictures that [read] returns to the message field of [chat], or tells why it cannot. */
    suspend fun attach(chat: OpenChat, read: suspend () -> PickedImages) {
        if (!acceptsImages(chat)) return toasts.error(ImageLimits.UNSUPPORTED)
        val picked = read()
        val refused = chat.composer.attach(picked.images)
        (picked.problem ?: refused)?.let(toasts::error)
    }

    private fun acceptsImages(chat: OpenChat): Boolean = chat.detail?.head?.supportsImages != false

    /**
     * Sends or plans what is in the message field of [chat]. Asks through [confirmRepeat] first
     * when the same message went out a moment ago.
     */
    fun send(chat: OpenChat, confirmRepeat: (send: () -> Unit) -> Unit) {
        val composer = chat.composer
        if (composer.isEmpty) return
        val plan = session.planTime(composer)
        val planAt = plan?.let(env.times::nextOccurrence)
        // They were picked before the computer changed; it would leave them out without a word.
        val isRefused = composer.files.isNotEmpty() && session.me?.fileMentions == false ||
            composer.skills.isNotEmpty() && session.me?.promptCommands == false
        if (isRefused) return toasts.error(MENTIONS_OFF)
        sendBlockedReason(plan != null, planAt != null, composer.images.size, acceptsImages(chat))?.let {
            toasts.error(it)
            return
        }
        when {
            planAt != null -> plan(chat.ref, composer, planAt)
            SendGuard.isLikelyRepeat(composer.lastSent, composer.peek().text, env.times.now()) ->
                confirmRepeat { deliver(chat) }
            else -> deliver(chat)
        }
    }

    private fun deliver(chat: OpenChat) {
        val ref = chat.ref
        val composer = chat.composer
        if (composer.isEmpty) return
        val outgoing = composer.take()
        val sent = SentMessage(outgoing.text, env.times.now())
        val earlier = composer.lastSent
        composer.lastSent = sent
        composer.unconfirmed += 1
        val notArrived = if (outgoing.isDictated) env.spoken.sent(session, chat, outgoing.text) else null
        val takeBack = {
            notArrived?.invoke()
            composer.restore(outgoing)
        }
        session.request(fallback = takeBack) {
            try {
                val images = withContext(env.work) { outgoing.images.map(::encode) }
                // Every attempt carries the same ID, so the computer never takes it twice.
                val request = SendPromptRequest(outgoing.text, images, SendGuard.newRequestId(), outgoing.files, outgoing.skills)
                SendGuard.sendWithRetry { api.sendPrompt(ref.workspaceId, ref.chatId, request) }
            } catch (error: ApiException) {
                // It may have arrived: sending it again counts as a repeat.
                if (error.isUnanswered) throw ApiException(UNANSWERED, error.status)
                if (composer.lastSent === sent) composer.lastSent = earlier
                throw error
            } finally {
                composer.unconfirmed -= 1
            }
        }
    }

    private fun plan(ref: ChatRef, composer: Composer, at: Long) {
        val outgoing = composer.take()
        composer.unconfirmed += 1
        session.request(fallback = { composer.restore(outgoing) }) {
            try {
                val request = SchedulePromptRequest(outgoing.text, at, outgoing.files, outgoing.skills)
                api.schedule(ref.workspaceId, ref.chatId, request)
            } finally {
                composer.unconfirmed -= 1
            }
            composer.planTime = null
            toasts.show("Planned for ${env.times.day(at)}", ToastKind.Success)
        }
    }

    private fun encode(image: AttachedImage) = InlineImage(image.mimeType, Base64.encode(image.bytes))

    fun cancelTurn(ref: ChatRef) {
        session.request { api.cancelTurn(ref.workspaceId, ref.chatId) }
    }

    // Queue and planned messages

    fun sendQueued(chat: OpenChat, prompt: Long) = queueAction(chat, prompt, PromptAction.Send) {
        api.sendQueuedNow(chat.ref.workspaceId, chat.ref.chatId, prompt)
    }

    fun steer(chat: OpenChat, prompt: Long) = queueAction(chat, prompt, PromptAction.Steer) {
        api.steerQueued(chat.ref.workspaceId, chat.ref.chatId, prompt)
    }

    fun removeQueued(chat: OpenChat, prompt: Long) = queueAction(chat, prompt, PromptAction.Remove) {
        api.removeQueued(chat.ref.workspaceId, chat.ref.chatId, prompt)
        // Hidden at once; the next update from the computer confirms it.
        chat.showLocally { detail ->
            val head = detail.head
            detail.copy(
                head = head.copy(
                    queueItems = head.queueItems.filter { it.id != prompt },
                    connectingPromptId = head.connectingPromptId.takeIf { it != prompt },
                ),
            )
        }
    }

    private fun queueAction(chat: OpenChat, prompt: Long, action: PromptAction, block: suspend () -> Unit) {
        val running = chat.queueActions
        // Messages can be removed side by side, but only one is sent at a time.
        val sending = action != PromptAction.Remove && running.values.any { it != PromptAction.Remove }
        if (prompt in running || sending) return
        running[prompt] = action
        session.request {
            try {
                block()
            } finally {
                running.remove(prompt)
            }
        }
    }

    /** Changes a queued message. Returns why it failed, or `null`. */
    suspend fun editQueued(chat: OpenChat, prompt: Long, original: String, text: String): String? = try {
        api.editQueued(chat.ref.workspaceId, chat.ref.chatId, prompt, EditPromptRequest(original, text))
        chat.showLocally { detail ->
            val items = detail.head.queueItems.map {
                if (it.id == prompt && it.text == original) it.copy(text = text) else it
            }
            detail.copy(head = detail.head.copy(queueItems = items))
        }
        null
    } catch (error: ApiException) {
        error.message
    }

    fun sendScheduled(chat: OpenChat, prompt: Long) = scheduledAction(chat, prompt, PromptAction.Send) {
        api.sendScheduledNow(chat.ref.workspaceId, chat.ref.chatId, prompt)
    }

    fun removeScheduled(chat: OpenChat, prompt: Long) = scheduledAction(chat, prompt, PromptAction.Remove) {
        api.removeScheduled(chat.ref.workspaceId, chat.ref.chatId, prompt)
    }

    private fun scheduledAction(chat: OpenChat, prompt: Long, action: PromptAction, block: suspend () -> Unit) {
        if (chat.scheduledActions.isNotEmpty()) return
        chat.scheduledActions[prompt] = action
        session.request {
            try {
                block()
            } finally {
                chat.scheduledActions.remove(prompt)
            }
        }
    }

    // Background work

    /** The button stays busy until the task is gone from the chat. */
    fun stopTask(chat: OpenChat, task: String) {
        if (chat.stoppingTasks.put(task, true) != null) return
        session.request(fallback = { chat.stoppingTasks.remove(task) }) {
            api.stopBackgroundTask(chat.ref.workspaceId, chat.ref.chatId, task)
        }
    }

    fun cancelWakeup(chat: OpenChat, atSecs: Long) {
        chat.cancellingWakeupAt = atSecs
        session.request(fallback = { chat.cancellingWakeupAt = null }) {
            api.cancelWakeup(chat.ref.workspaceId, chat.ref.chatId)
        }
    }

    fun cancelUsageLimitContinue(chat: OpenChat) {
        if (chat.cancellingUsageLimit) return
        chat.cancellingUsageLimit = true
        session.request(fallback = { chat.cancellingUsageLimit = false }) {
            api.cancelUsageLimitContinue(chat.ref.workspaceId, chat.ref.chatId)
        }
    }

    // Approvals. These return whether the computer took the answer.

    suspend fun answerPermission(ref: ChatRef, request: String, option: String): Boolean = attempt {
        api.answerPermission(ref.workspaceId, ref.chatId, PermissionAnswer(request, option))
    }

    suspend fun answerPlan(ref: ChatRef, request: String, accepted: Boolean): Boolean = attempt {
        api.answerPlan(ref.workspaceId, ref.chatId, PlanAnswer(request, accepted))
        if (accepted) toasts.show("Plan approved", ToastKind.Success) else toasts.show("Plan rejected")
    }

    /**
     * Applies the checked setup changes, or rejects all of them. It goes on when the screen is left.
     * The computer has the values and checks them again.
     */
    fun answerSetup(chat: OpenChat, accepted: Boolean) {
        val choice = chat.setup ?: return
        if (choice.sending || accepted && choice.count == 0) return
        val checked = if (accepted) choice.checked.sorted() else emptyList()
        choice.sending = true
        session.request(fallback = { choice.sending = false }) {
            api.answerSetup(
                chat.ref.workspaceId, chat.ref.chatId, SetupAnswer(choice.proposal.requestId, accepted, checked),
            )
            if (accepted) toasts.show("Changes confirmed", ToastKind.Success) else toasts.show("Changes rejected")
        }
    }

    /**
     * Rejects a plan and tells the agent why, in one step on the computer. It goes on when the
     * screen is left, and a reason that did not arrive stays in [draft] or goes to the message
     * field. Returns whether the plan is answered, here or elsewhere.
     */
    suspend fun rejectPlan(chat: OpenChat, draft: RejectionDraft): Boolean {
        if (draft.sending) return false
        draft.startSending(chat.detail)
        return env.scope.async {
            val answer = PlanAnswer(draft.requestId, accepted = false, draft.reason)
            val rejected = attempt {
                try {
                    // The computer takes the same rejection only once.
                    SendGuard.sendWithRetry {
                        try {
                            api.answerPlan(chat.ref.workspaceId, chat.ref.chatId, answer)
                        } catch (error: ApiException) {
                            if (error.isUnanswered) draft.unconfirmed = true
                            throw error
                        }
                    }
                } catch (error: ApiException) {
                    throw if (error.isUnanswered) ApiException(UNANSWERED, error.status) else error
                }
            }
            draft.sending = false
            if (rejected) {
                if (chat.composer.rejection === draft) chat.composer.rejection = null
                toasts.show("Plan rejected")
            }
            // The chat may have been closed and opened again meanwhile.
            session.openChat?.takeIf { it.ref == chat.ref }?.let(session::settleRejection)
            chat.composer.rejection !== draft
        }.await()
    }

    // Options, provider, and account

    fun setOption(ref: ChatRef, option: String, value: String, label: String) {
        session.request {
            api.setOption(ref.workspaceId, ref.chatId, SetOptionRequest(option, value))
            toasts.show("Updated $label", ToastKind.Success)
        }
    }

    suspend fun switchAccount(ref: ChatRef, request: SwitchAccountRequest, label: String): Boolean = attempt {
        api.switchAccount(ref.workspaceId, ref.chatId, request)
        toasts.show("Switched to $label", ToastKind.Success)
    }

    suspend fun switchProvider(ref: ChatRef, provider: String, label: String): Boolean = attempt {
        api.switchProvider(ref.workspaceId, ref.chatId, provider)
        toasts.show("Switched to $label", ToastKind.Success)
    }

    // Chat list

    /** Starts a chat, which opens as soon as the computer lists it; [onOpened] is called then. */
    suspend fun create(workspace: String, request: CreateChatRequest, onOpened: (ChatRef) -> Unit = {}): Boolean {
        session.openNextChat = NextChat(workspace, request, onOpened)
        val created = attempt { api.createChat(workspace, request) }
        if (created) toasts.show("Starting new chat…", ToastKind.Success) else session.openNextChat = null
        return created
    }

    fun setMarked(ref: ChatRef, marked: Boolean) {
        session.showMarked(ref, marked)
        session.request(fallback = { session.showMarked(ref, !marked) }) {
            api.setMarked(ref.workspaceId, ref.chatId, marked)
        }
    }

    /** Renames a chat. The title shows at once; the old one comes back when the computer did not get it. */
    fun rename(ref: ChatRef, title: String) {
        val before = session.titleOf(ref)
        session.showSummary(ref) { it.copy(title = title) }
        val takeBack = {
            // Somebody may have renamed it again meanwhile.
            session.showSummary(ref) { if (before != null && it.title == title) it.copy(title = before) else it }
        }
        session.request(fallback = takeBack) { api.renameChat(ref.workspaceId, ref.chatId, title) }
    }

    /** Archives a chat: it goes away at once and the toast offers to undo it. */
    fun archive(chat: ChatSummary) {
        val ref = ChatRef(chat.workspaceId, chat.chatId)
        if (session.openChat?.ref == ref) session.closeChat()
        session.changeActive(ref.workspaceId) { list -> list.filter { it.chatId != ref.chatId } }
        session.request(fallback = { session.reload(ref.workspaceId) }) {
            api.archive(ref.workspaceId, ref.chatId)
            // Chats without messages are closed, not archived.
            if (chat.messageCount == 0) {
                toasts.show("Empty chat closed")
            } else {
                toasts.show("Chat archived. Tap to undo.") { undoArchive(ref) }
            }
            // The computer answers before it archives: show its real list in case it kept the chat.
            delay(ARCHIVE_CHECK_WAIT)
            session.reload(ref.workspaceId)
        }
    }

    private fun undoArchive(ref: ChatRef) {
        session.request {
            api.restore(ref.workspaceId, ref.chatId)
            session.reload(ref.workspaceId)
        }
    }

    /** Moves the open archived chat back to the active ones and shows it there. */
    fun restore(chat: OpenChat) {
        if (chat.restoring) return
        chat.restoring = true
        session.request {
            try {
                api.restore(chat.ref.workspaceId, chat.ref.chatId)
                toasts.show("Restoring chat…", ToastKind.Success)
                delay(RESTORE_WAIT)
                if (session.openChat === chat) {
                    session.closeChat()
                    session.selectTab(HomeTab.Chats)
                    session.openChat(chat.ref)
                }
            } finally {
                chat.restoring = false
            }
        }
    }

    private suspend fun attempt(block: suspend () -> Unit): Boolean = try {
        block()
        true
    } catch (error: ApiException) {
        session.report(error)
        false
    }

    private companion object {
        const val UNANSWERED = "No answer from CresoEdit. Check the chat before you send it again."
        const val MENTIONS_OFF = "The computer does not take attached files or skills any more. Remove them first."
        const val ARCHIVE_CHECK_WAIT = 1_500L
        const val RESTORE_WAIT = 450L
    }
}
