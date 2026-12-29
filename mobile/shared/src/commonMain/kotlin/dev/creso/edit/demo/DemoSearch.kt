package dev.creso.edit.demo

import dev.creso.edit.api.ChatDetail
import dev.creso.edit.api.MessageRole
import dev.creso.edit.api.SearchHit
import dev.creso.edit.api.SearchResults
import dev.creso.edit.api.SnippetPart

/** The search of the demo. Real chats are searched on the computer, with the same rules. */
internal object DemoSearch {
    private const val BEFORE = 32
    private const val LENGTH = 140

    fun search(chats: List<ChatDetail>, query: String): SearchResults {
        val words = query.split(' ', '\n', '\t').filter { it.isNotEmpty() }
        if (words.isEmpty()) return SearchResults()
        return SearchResults(chats.sortedBy { it.summary.archived }.mapNotNull { hit(it, words) })
    }

    private fun hit(chat: ChatDetail, words: List<String>): SearchHit? {
        val summary = chat.summary
        val matching = chat.messages.withIndex().filter { (_, message) ->
            message.role != MessageRole.System && matches(message.text, words)
        }
        val first = matching.firstOrNull()
        val text = first?.value?.text ?: summary.title.takeIf { matches(it, words) } ?: return null
        return SearchHit(
            summary.chatId, summary.title, summary.providerLabel, summary.archived, summary.updatedAtSecs,
            first?.index, matching.size, snippet(text, words),
        )
    }

    private fun matches(text: String, words: List<String>) = words.all { text.contains(it, ignoreCase = true) }

    /** The text around its first match, with every word marked. */
    private fun snippet(text: String, words: List<String>): List<SnippetPart> {
        val start = (words.minOf { text.indexOf(it, ignoreCase = true) } - BEFORE).coerceAtLeast(0)
        val end = (start + LENGTH).coerceAtMost(text.length)
        val shown = (if (start > 0) "…" else "") + text.substring(start, end).replace('\n', ' ') + (if (end < text.length) "…" else "")
        val marked = BooleanArray(shown.length)
        for (word in words) {
            var at = shown.indexOf(word, ignoreCase = true)
            while (at >= 0) {
                marked.fill(true, at, at + word.length)
                at = shown.indexOf(word, at + word.length, ignoreCase = true)
            }
        }
        val edges = listOf(0) + (1 until shown.length).filter { marked[it] != marked[it - 1] } + shown.length
        return edges.zipWithNext { from, to -> SnippetPart(shown.substring(from, to), marked[from]) }
    }
}
