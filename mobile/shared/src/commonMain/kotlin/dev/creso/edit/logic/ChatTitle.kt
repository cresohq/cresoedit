package dev.creso.edit.logic

/** What the user can type as the title of a chat. */
object ChatTitle {
    /** [text] on one line, with at most [max] Unicode characters: the computer cuts off the rest. */
    fun typed(text: String, max: Int): String {
        val line = text.replace("\r\n", " ").replace('\n', ' ').replace('\r', ' ')
        return line.take(end(line, max))
    }

    /** Whether nothing more fits into [title]. */
    fun isFull(title: String, max: Int): Boolean = end(title, max) == title.length && end(title, max - 1) < title.length

    /** What to save, or `null` when [text] is no title. */
    fun toSave(text: String): String? = text.trim().ifEmpty { null }

    /** Where the first [max] characters end. A character outside of the basic plane, like an emoji, is two `Char`s. */
    private fun end(text: String, max: Int): Int {
        var index = 0
        repeat(max) {
            if (index >= text.length) return text.length
            val isPair = text[index].isHighSurrogate() && index + 1 < text.length && text[index + 1].isLowSurrogate()
            index += if (isPair) 2 else 1
        }
        return index
    }
}
