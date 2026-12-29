package dev.creso.edit.logic

import dev.creso.edit.api.FileMatch
import dev.creso.edit.api.FileMention
import dev.creso.edit.api.PromptCommand
import dev.creso.edit.api.PromptCommands
import dev.creso.edit.api.PromptSkill

/** The `/word` or `@word` that is being typed at the caret, by the rules of the computer. */
data class TypedWord(
    val kind: Kind,
    /** Where its first sign is in the message. */
    val start: Int,
    val end: Int,
    /** Without the first sign. */
    val query: String,
    /** Nothing is before it, so an agent reads it as a command. */
    val startsMessage: Boolean,
) {
    enum class Kind { Command, File }

    companion object {
        /** Longest word that files are searched for, in bytes. */
        private const val MAX_QUERY_BYTES = 256

        /** The word that ends at [caret]. What is in [picked] was chosen from a list already. */
        fun at(message: String, caret: Int, picked: List<String>): TypedWord? {
            val word = command(message, caret) ?: file(message, caret) ?: return null
            val isPicked = picked.any { message.startsWith(it, word.start) && word.start + it.length >= word.end }
            return word.takeUnless { isPicked }
        }

        /** Alone on its line, and not a path. */
        private fun command(message: String, caret: Int): TypedWord? {
            val line = message.take(caret).substringAfterLast('\n').trimStart()
            val query = line.removePrefix("/")
            val isAlone = message.drop(caret).substringBefore('\n').isBlank()
            if (query == line || !isAlone || !query.all(::isInCommand)) return null
            val start = caret - line.length
            return TypedWord(Kind.Command, start, caret, query, message.take(start).isBlank())
        }

        private fun isInCommand(char: Char) = char in 'a'..'z' || char in 'A'..'Z' || char in '0'..'9' || char in "-_:."

        /** After a space, so an e-mail address is none, and up to the end of the word. */
        private fun file(message: String, caret: Int): TypedWord? {
            if (message.getOrNull(caret)?.isWhitespace() == false) return null
            val word = message.take(caret).takeLastWhile { !it.isWhitespace() }
            val query = word.removePrefix("@")
            if (query == word || '@' in query || query.encodeToByteArray().size > MAX_QUERY_BYTES) return null
            val start = caret - word.length
            return TypedWord(Kind.File, start, caret, query, message.take(start).isBlank())
        }
    }
}

/** One row of the list for `/` or `@`. */
sealed interface Suggestion {
    data class Command(val command: PromptCommand) : Suggestion

    /** [text] stands for it in the message. */
    data class Skill(val skill: PromptSkill, val text: String = "/${skill.name}") : Suggestion

    data class File(val file: FileMatch) : Suggestion
}

object Mentions {
    /** Most files and most skills of one message, the same as on the computer (`src/protocol/mention.rs`). */
    const val MAX = 20
    const val TOO_MANY = "Attach at most $MAX files to one message."

    /** What `/` offers for [word]: commands that start with it, then others that contain it, then skills. */
    fun commands(word: TypedWord, offered: PromptCommands): List<Suggestion> {
        val (starting, containing) = offered.commands
            .filter { word.startsMessage && it.name.contains(word.query, ignoreCase = true) }
            .partition { it.name.startsWith(word.query, ignoreCase = true) }
        val skills = offered.skills.filter { it.name.startsWith(word.query, ignoreCase = true) }
        return (starting + containing).map(Suggestion::Command) + skills.map { skill ->
            // The computer must not take the agent's command of the same name for the skill.
            val isCommand = offered.commands.any { it.name.equals(skill.name, ignoreCase = true) }
            Suggestion.Skill(skill, if (isCommand) "/skill:${skill.name}" else "/${skill.name}")
        }
    }

    /** The words for the file at [path] in a message: its name, or more when [others] have the same name. */
    fun textFor(path: String, others: List<FileMention>): String {
        others.find { it.path == path }?.let { return it.text }
        val names = listOf("@${path.substringAfterLast('/')}", "@$path")
        return names.find { name -> others.none { it.text == name } } ?: "@./$path"
    }

    /** [message] without [text], unless it is part of a longer word or of one of the [others]. */
    fun without(message: String, text: String, others: List<String>): String = replace(message, text, "", others)

    /** [message] with [by] wherever [text] stands for itself. An empty [by] takes the space after it along. */
    fun replace(message: String, text: String, by: String, others: List<String>): String {
        val longer = others.filter { it.length > text.length && it.startsWith(text) }
        var rest = message
        var from = 0
        while (true) {
            val start = rest.indexOf(text, from)
            if (start < 0 || text.isEmpty()) return rest
            val end = start + text.length
            val isWord = (start == 0 || rest[start - 1].isWhitespace()) && endsWord(rest, end)
            if (isWord && longer.none { rest.startsWith(it, start) }) {
                rest = rest.replaceRange(start, if (by.isEmpty() && rest.getOrNull(end) == ' ') end + 1 else end, by)
                from = start + by.length
            } else {
                from = end
            }
        }
    }

    /** Whether a word is over at [end]; a dot or comma may follow, but not as part of a name. */
    private fun endsWord(message: String, end: Int): Boolean =
        message.drop(end).trimStart('.', ',', ':', ';', '!', '?', ')').firstOrNull()?.isWhitespace() != false
}
