package dev.creso.edit.api

import kotlinx.serialization.Serializable

/** A command of a chat's agent. */
@Serializable
data class PromptCommand(
    /** Without the slash. */
    val name: String,
    val description: String = "",
    /** What can follow the name. */
    val inputHint: String? = null,
)

/** A skill saved in CresoEdit; [description] is the first line of its text. */
@Serializable
data class PromptSkill(val name: String, val description: String = "")

/** What `/` offers. Commands of the agent only work at the start of a message. */
@Serializable
data class PromptCommands(val commands: List<PromptCommand> = emptyList(), val skills: List<PromptSkill> = emptyList())

/** A file or folder; [path] starts at the project's folder. */
@Serializable
data class FileMatch(val path: String, val folder: Boolean = false) {
    val name: String get() = path.substringAfterLast('/')

    /** The folder it is in, empty at the top of the project. */
    val parent: String get() = path.substringBeforeLast('/', "")
}

/** The best matches, best first. */
@Serializable
data class FileMatches(val files: List<FileMatch> = emptyList())

/** A picked file or folder. [text] stands for it in the message, such as `@main.rs`. */
@Serializable
data class FileMention(val path: String, val text: String)

/** A picked skill. [text] stands for it in the message, such as `/review`. */
@Serializable
data class SkillMention(val name: String, val text: String)
