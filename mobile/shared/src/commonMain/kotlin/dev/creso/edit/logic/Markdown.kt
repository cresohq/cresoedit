package dev.creso.edit.logic

/** A piece of text inside a block. */
sealed interface Inline {
    data class Text(val text: String) : Inline
    data class Code(val text: String) : Inline
    data class Strong(val children: List<Inline>) : Inline
    data class Emphasis(val children: List<Inline>) : Inline
    data class Link(val text: String, val url: String) : Inline

    /** A file on the computer: shown like code, because the phone cannot open it. */
    data class FileReference(val text: String) : Inline
    data object Break : Inline
}

data class MarkdownItem(
    /** State of a task (`- [x]`), `null` for other items. */
    val checked: Boolean?,
    val content: List<Inline>,
    /** What follows below the first text: lists, code, and further paragraphs. */
    val nested: List<MarkdownBlock>,
)

sealed interface MarkdownBlock {
    data class Paragraph(val content: List<Inline>) : MarkdownBlock
    data class Heading(val level: Int, val content: List<Inline>) : MarkdownBlock
    data class Code(val language: String, val code: String) : MarkdownBlock
    data class Quote(val content: List<Inline>) : MarkdownBlock

    /** A list; [start] is the first number of a numbered one, else `null`. */
    data class Items(val start: Int?, val items: List<MarkdownItem>) : MarkdownBlock
    data class Table(val header: List<List<Inline>>, val rows: List<List<List<Inline>>>) : MarkdownBlock
    data object Rule : MarkdownBlock
}

/** Reads the Markdown of messages and plans, with the same rules as `web/markdown.js`. */
object Markdown {
    private val FENCE_START = Regex("""^ {0,3}(`{3,}|~{3,})(.*)$""")
    private val HEADING = Regex("""^(#{1,4})\s+(.+)$""")
    private val THEMATIC_BREAK = Regex("""^\s*(?:(?:-\s*){3,}|(?:\*\s*){3,}|(?:_\s*){3,})$""")
    private val LIST_ITEM = Regex("""^([ \t]*)(?:[-*+]|(\d{1,9})[.)])[ \t]+(.*)$""")
    private val TABLE_SEPARATOR = Regex("""^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)+\|?\s*$""")
    private val TASK = Regex("""^\[([ xX])](?:[ \t]+(.*)|$)""")

    /** Code, bold, italics, `[label](url)`, `<file:…>`, and bare file and web addresses. */
    private val INLINE = Regex(
        """`[^`\n]+`|\*\*[^*\n]+\*\*|\*[^*\n]+\*""" +
            """|\[([^\]]+)\]\((?:(https?://[^)\s]+)|(file:/[^)\s]+)|<(file:/[^<>]+)>)\)""" +
            """|<(file:/[^\s<>]+)>|(file:/[^\s<>()`]+)|https?://[^\s<>)]+""",
    )
    private val LINE_RANGE = Regex("""^L?(\d+)(?:-L?(\d+))?$""", RegexOption.IGNORE_CASE)
    private const val TRAILING_PUNCTUATION = ".,;:!?"

    fun parse(text: String): List<MarkdownBlock> = Reader(text.replace("\r\n", "\n").split("\n")).blocks()

    /** The start of a list item, with the columns where its marker and its text begin. */
    private class Marker(val indent: Int, val textIndent: Int, val number: Int?, val text: String)

    private class Reader(private val lines: List<String>) {
        private var at = 0

        fun blocks(): List<MarkdownBlock> = buildList {
            while (at < lines.size) next()?.let(::add)
        }

        private fun next(): MarkdownBlock? {
            val line = lines[at]
            FENCE_START.find(line)?.let { return code(it, indentation(line)) }
            if (line.isBlank()) {
                at += 1
                return null
            }
            if (THEMATIC_BREAK.matches(line)) {
                at += 1
                return MarkdownBlock.Rule
            }
            HEADING.find(line)?.let {
                at += 1
                return MarkdownBlock.Heading(it.groupValues[1].length, inline(it.groupValues[2]))
            }
            if ('|' in line && lines.getOrNull(at + 1)?.let(TABLE_SEPARATOR::matches) == true) return table()
            if (line.startsWith(">")) return quote()
            marker(line)?.let { return list(it) }
            return paragraph()
        }

        /** Reads code up to its closing fence, without the [indent] of its opening one. */
        private fun code(start: MatchResult, indent: Int): MarkdownBlock {
            val (fence, info) = start.destructured
            val end = Regex("^ {0,3}${Regex.escape(fence.take(1))}{${fence.length},}[ \\t]*$")
            at += 1
            val code = mutableListOf<String>()
            while (at < lines.size) {
                val line = withoutIndent(lines[at++], indent)
                if (end.matches(line)) break
                code += line
            }
            val language = info.trim().split(' ', '\t').first().ifEmpty { "code" }
            return MarkdownBlock.Code(language, code.joinToString("\n"))
        }

        private fun table(): MarkdownBlock {
            val header = cells(lines[at])
            at += 2
            val rows = mutableListOf<List<List<Inline>>>()
            while (at < lines.size && lines[at].isNotBlank() && '|' in lines[at]) {
                val row = cells(lines[at++])
                rows += header.indices.map { inline(row.getOrElse(it) { "" }) }
            }
            return MarkdownBlock.Table(header.map(::inline), rows)
        }

        private fun cells(row: String): List<String> =
            row.trim().removePrefix("|").removeSuffix("|").split("|").map { it.trim() }

        private fun quote(): MarkdownBlock {
            val quoted = mutableListOf<String>()
            while (at < lines.size && lines[at].startsWith(">")) {
                val line = lines[at++].drop(1)
                quoted += if (line.firstOrNull()?.isWhitespace() == true) line.drop(1) else line
            }
            return MarkdownBlock.Quote(joined(quoted))
        }

        private fun paragraph(): MarkdownBlock {
            val text = mutableListOf(lines[at++])
            while (at < lines.size && !startsBlock(lines[at])) text += lines[at++]
            return MarkdownBlock.Paragraph(joined(text))
        }

        private fun startsBlock(line: String): Boolean =
            line.isBlank() || line.startsWith(">") || FENCE_START.matches(line) ||
                HEADING.matches(line) || THEMATIC_BREAK.matches(line) || LIST_ITEM.matches(line)

        private fun joined(texts: List<String>): List<Inline> =
            texts.flatMapIndexed { index, text ->
                if (index == 0) inline(text) else listOf(Inline.Break) + inline(text)
            }

        private fun marker(line: String?): Marker? {
            val match = line?.let(LIST_ITEM::find) ?: return null
            if (THEMATIC_BREAK.matches(line)) return null
            val (space, number, text) = match.destructured
            val indent = indentation(space)
            return Marker(indent, indent + line.length - space.length - text.length, number.toIntOrNull(), text)
        }

        private fun indentation(line: String): Int =
            line.takeWhile { it == ' ' || it == '\t' }.fold(0) { width, char -> width + if (char == '\t') 4 else 1 }

        /** Drops the blank start of [line], but at most [columns] of it. */
        private fun withoutIndent(line: String, columns: Int): String {
            var width = 0
            return line.dropWhile { char ->
                (width < columns && (char == ' ' || char == '\t')).also { width += if (char == '\t') 4 else 1 }
            }
        }

        private fun list(first: Marker): MarkdownBlock.Items {
            val ordered = first.number != null
            val items = mutableListOf<MarkdownItem>()
            var marker: Marker? = first
            while (marker != null && marker.indent == first.indent && (marker.number != null) == ordered) {
                items += item(marker)
                marker = marker(lines.getOrNull(at))
            }
            return MarkdownBlock.Items(first.number, items)
        }

        private fun item(marker: Marker): MarkdownItem {
            val task = TASK.find(marker.text)
            val content = mutableListOf<Inline>()
            val nested = mutableListOf<MarkdownBlock>()
            val fence = FENCE_START.find(marker.text)
            if (fence != null) {
                nested += code(fence, marker.textIndent)
            } else {
                content += inline(if (task == null) marker.text else task.groupValues[2])
                at += 1
            }
            while (at < lines.size) {
                val afterGap = skipGap(marker.indent)
                val line = lines[at]
                if (line.isBlank() || indentation(line) <= marker.indent || THEMATIC_BREAK.matches(line)) break
                val inner = marker(line)
                val innerFence = FENCE_START.find(line.trimStart())
                when {
                    inner != null -> nested += list(inner)
                    innerFence != null -> nested += code(innerFence, indentation(line))
                    else -> {
                        val text = inline(line.trim())
                        val last = nested.lastOrNull()
                        if (!afterGap && last == null) {
                            content += Inline.Break
                            content += text
                        } else if (!afterGap && last is MarkdownBlock.Paragraph) {
                            nested[nested.lastIndex] = MarkdownBlock.Paragraph(last.content + Inline.Break + text)
                        } else {
                            nested += MarkdownBlock.Paragraph(text)
                        }
                        at += 1
                    }
                }
            }
            return MarkdownItem(task?.let { it.groupValues[1] != " " }, content, nested)
        }

        /** Skips blank lines when the item or its list goes on behind them; says whether it did. */
        private fun skipGap(indent: Int): Boolean {
            var next = at
            while (lines.getOrNull(next)?.isBlank() == true) next += 1
            val line = lines.getOrNull(next) ?: return false
            if (next == at || (indentation(line) <= indent && marker(line)?.indent != indent)) return false
            at = next
            return true
        }
    }

    internal fun inline(text: String): List<Inline> = buildList {
        var last = 0
        for (match in INLINE.findAll(text)) {
            if (match.range.first > last) add(Inline.Text(text.substring(last, match.range.first)))
            addAll(token(match))
            last = match.range.last + 1
        }
        if (last < text.length) add(Inline.Text(text.substring(last)))
    }

    private fun token(match: MatchResult): List<Inline> {
        val token = match.value
        val (label, webUrl, fileUrl, wrappedFile, fileLink, bareFile) = match.destructured
        val file = fileUrl.ifEmpty { wrappedFile }.ifEmpty { fileLink }
            .ifEmpty { bareFile.trimEnd { it in TRAILING_PUNCTUATION } }
        return when {
            token.startsWith("`") -> listOf(Inline.Code(token.drop(1).dropLast(1)))
            token.startsWith("**") -> listOf(Inline.Strong(inline(token.drop(2).dropLast(2))))
            token.startsWith("*") -> listOf(Inline.Emphasis(inline(token.drop(1).dropLast(1))))
            file.isNotEmpty() -> listOfNotNull(
                Inline.FileReference(fileText(file, label)),
                bareFile.drop(file.length).takeIf { bareFile.isNotEmpty() && it.isNotEmpty() }?.let(Inline::Text),
            )
            else -> listOf(Inline.Link(label.ifEmpty { token }, webUrl.ifEmpty { token }))
        }
    }

    /** `main.rs:12–20` for `file:/src/main.rs#L12-L20`, or the link's own label. */
    private fun fileText(uri: String, label: String): String {
        val path = uri.substringBefore('#')
        val name = path.substringBefore('?').substringAfterLast('/').ifEmpty { path }
        val filename = decodePercent(name) ?: name
        val range = LINE_RANGE.find(uri.substringAfter('#', "").substringBefore('#'))
        val location = when {
            range == null -> ""
            range.groupValues[2].isEmpty() -> ":${range.groupValues[1]}"
            else -> ":${range.groupValues[1]}–${range.groupValues[2]}"
        }
        val plain = label.removeSurrounding("`")
        return if (plain.isNotEmpty() && plain != filename) plain else filename + location
    }

    /** `null` when the escapes are malformed. */
    private fun decodePercent(text: String): String? {
        if ('%' !in text) return text
        val bytes = mutableListOf<Byte>()
        var at = 0
        while (at < text.length) {
            if (text[at] == '%') {
                bytes += (text.drop(at + 1).take(2).takeIf { it.length == 2 }?.toIntOrNull(16) ?: return null).toByte()
                at += 3
            } else {
                val end = text.indexOf('%', at).let { if (it < 0) text.length else it }
                bytes += text.substring(at, end).encodeToByteArray().toList()
                at = end
            }
        }
        return try {
            bytes.toByteArray().decodeToString(throwOnInvalidSequence = true)
        } catch (_: CharacterCodingException) {
            null
        }
    }
}
