package dev.creso.edit.session

import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.creso.edit.api.ApiException
import dev.creso.edit.api.SearchHit
import dev.creso.edit.api.SearchResults
import dev.creso.edit.live.ChatRef
import dev.creso.edit.live.LinkStatus
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** What the list shows instead of the chats while there is a query. */
sealed interface SearchState {
    data object Running : SearchState
    data class Found(val workspace: String, val results: SearchResults) : SearchState {
        /** Kept here, so that going back from a hit leads to the same place in the results. */
        val scroll = LazyListState()
    }

    /** The computer did not answer. */
    data object NoConnection : SearchState
    data class Failed(val message: String) : SearchState
}

/** Searches the chats of the selected project, which happens on the computer. Without a query it does nothing. */
class ChatSearch internal constructor(private val session: ComputerSession) {
    /** The text of the field. */
    var query by mutableStateOf("")
        private set

    /** `null` without a query. It always belongs to the current [query]. */
    var state by mutableStateOf<SearchState?>(null)
        private set

    private var job: Job? = null

    fun type(text: String) {
        val before = query.trim()
        query = text.take(MAX_LENGTH)
        if (query.trim() != before) start(PAUSE)
    }

    fun clear() = type("")

    /** Searches again after it failed, or as soon as the computer can be reached. */
    fun retry() {
        if (session.link == LinkStatus.NotReachable) session.retry()
        start(pause = 0)
    }

    /** Searches in the project that is selected now. */
    internal fun projectChanged() = start(pause = 0)

    /** The connection is new: a search that still waits may do so on one that is dead. */
    internal fun reconnected() {
        if (state == SearchState.NoConnection || state == SearchState.Running) start(pause = 0)
    }

    /** Waiting for an answer would take long, on the iPhone more than a minute. */
    internal fun notReachable() {
        if (state != SearchState.Running) return
        job?.cancel()
        state = SearchState.NoConnection
    }

    /** Ending the older search also ends it on the computer. */
    private fun start(pause: Long) {
        job?.cancel()
        val words = query.trim()
        val workspace = session.selectedWorkspace
        if (words.isEmpty() || workspace == null) {
            state = null
            return
        }
        if (session.link == LinkStatus.NotReachable) {
            state = SearchState.NoConnection
            return
        }
        state = SearchState.Running
        job = session.env.scope.launch {
            delay(pause)
            state = try {
                SearchState.Found(workspace, session.api.searchChats(workspace, words))
            } catch (error: ApiException) {
                when {
                    error.isUnanswered -> SearchState.NoConnection
                    error.status == 401 -> return@launch session.markRevoked()
                    else -> SearchState.Failed(error.message.orEmpty())
                }
            }
        }
    }

    /** The hit as its chat is now; it may have been renamed, restored, or archived since the search. */
    fun current(workspace: String, hit: SearchHit): SearchHit =
        session.listed(ChatRef(workspace, hit.chatId))?.let { hit.copy(title = it.title, archived = it.archived) } ?: hit

    private companion object {
        /** Typing faster than this starts one search. */
        const val PAUSE = 300L
        const val MAX_LENGTH = 200
    }
}
