package dev.creso.edit.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import dev.creso.edit.logic.Inline
import dev.creso.edit.logic.Markdown
import dev.creso.edit.logic.MarkdownBlock
import dev.creso.edit.logic.MarkdownItem
import kotlinx.coroutines.delay

/** Shows Markdown of an agent, a plan, or a manual test. */
@Composable
fun MarkdownView(text: String, modifier: Modifier = Modifier) {
    val blocks = remember(text) { Markdown.parse(text) }
    Column(modifier, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        for (block in blocks) Block(block)
    }
}

@Composable
private fun Block(block: MarkdownBlock) {
    when (block) {
        is MarkdownBlock.Paragraph -> Text(styled(block.content))
        is MarkdownBlock.Heading -> Text(
            styled(block.content),
            fontWeight = FontWeight.SemiBold,
            style = when (block.level) {
                1 -> MaterialTheme.typography.titleLarge
                2 -> MaterialTheme.typography.titleMedium
                else -> MaterialTheme.typography.titleSmall
            },
        )
        is MarkdownBlock.Code -> CodeBlock(block)
        is MarkdownBlock.Quote -> {
            val line = Creso.colors.border
            Text(
                styled(block.content),
                Modifier.drawBehind { drawLine(line, Offset(2f, 0f), Offset(2f, size.height), 3.dp.toPx()) }.padding(start = 12.dp),
                color = Creso.colors.muted,
            )
        }
        is MarkdownBlock.Items -> Items(block)
        is MarkdownBlock.Table -> Table(block)
        MarkdownBlock.Rule -> HorizontalDivider(color = Creso.colors.border)
    }
}

@Composable
private fun Items(list: MarkdownBlock.Items) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        list.items.forEachIndexed { index, item ->
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                ItemMark(item, list.start?.plus(index))
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    if (item.content.isNotEmpty() || item.nested.isEmpty()) Text(styled(item.content))
                    for (nested in item.nested) Block(nested)
                }
            }
        }
    }
}

@Composable
private fun ItemMark(item: MarkdownItem, number: Int?) {
    val mark = when (item.checked) {
        true -> "☑"
        false -> "☐"
        null -> if (number == null) "•" else "$number."
    }
    val state = item.checked?.let { if (it) "Done" else "Not done" }
    Text(
        mark,
        if (state == null) Modifier else Modifier.semantics { contentDescription = state },
        color = Creso.colors.muted,
    )
}

@Composable
private fun CodeBlock(block: MarkdownBlock.Code) {
    val shape = RoundedCornerShape(10.dp)
    Column(Modifier.fillMaxWidth().clip(shape).background(Creso.colors.background).border(1.dp, Creso.colors.border, shape)) {
        Row(Modifier.fillMaxWidth().background(Creso.colors.elevated).padding(start = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Muted(block.language, Modifier.weight(1f), maxLines = 1)
            CopyButton(block.code)
        }
        Box(Modifier.horizontalScroll(rememberScrollState())) {
            Text(
                block.code,
                Modifier.padding(12.dp),
                fontFamily = FontFamily.Monospace,
                softWrap = false,
                style = MaterialTheme.typography.bodySmall,
            )
        }
    }
}

@Composable
private fun CopyButton(code: String) {
    val texts = LocalApp.current.texts
    var copied by remember { mutableStateOf(false) }
    TextButton({
        copied = texts.copy(code)
    }) { Text(if (copied) "Copied" else "Copy", style = MaterialTheme.typography.labelMedium) }
    LaunchedEffect(copied) {
        delay(COPIED_TIME)
        copied = false
    }
}

/** How long a button shows that it copied something. */
internal const val COPIED_TIME = 1_400L

/** A table as wide as its content; it scrolls sideways when the screen is too narrow. */
@Composable
private fun Table(table: MarkdownBlock.Table) {
    val columns = table.header.size
    val shape = RoundedCornerShape(8.dp)
    Box(Modifier.horizontalScroll(rememberScrollState())) {
        Layout(
            content = {
                for (cell in table.header) Cell(cell, header = true)
                for (row in table.rows) for (cell in row) Cell(cell, header = false)
            },
            modifier = Modifier.clip(shape).border(1.dp, Creso.colors.border, shape),
        ) { cells, _ ->
            val widest = 240.dp.roundToPx()
            val widths = IntArray(columns) { column ->
                cells.indices.filter { it % columns == column }
                    .maxOf { cells[it].maxIntrinsicWidth(Constraints.Infinity).coerceAtMost(widest) }
            }
            val rows = cells.indices.groupBy { it / columns }.map { (_, row) ->
                val height = row.maxOf { cells[it].minIntrinsicHeight(widths[it % columns]) }
                row.map { cells[it].measure(Constraints.fixed(widths[it % columns], height)) }
            }
            layout(widths.sum(), rows.sumOf { it.first().height }) {
                var y = 0
                for (row in rows) {
                    var x = 0
                    for (cell in row) {
                        cell.place(x, y)
                        x += cell.width
                    }
                    y += row.first().height
                }
            }
        }
    }
}

@Composable
private fun Cell(content: List<Inline>, header: Boolean) {
    Text(
        styled(content),
        (if (header) Modifier.background(Creso.colors.elevated) else Modifier)
            .border(0.5.dp, Creso.colors.border).padding(horizontal = 10.dp, vertical = 6.dp),
        fontWeight = if (header) FontWeight.SemiBold else null,
        style = MaterialTheme.typography.bodySmall,
    )
}

@Composable
private fun styled(content: List<Inline>): AnnotatedString {
    val code = SpanStyle(fontFamily = FontFamily.Monospace, background = Creso.colors.elevated)
    val link = TextLinkStyles(SpanStyle(color = Creso.colors.accent, textDecoration = TextDecoration.Underline))
    val open = rememberLinkOpener()
    return remember(content, code, link.style, open) { buildAnnotatedString { append(content, code, link, open) } }
}

private fun AnnotatedString.Builder.append(content: List<Inline>, code: SpanStyle, link: TextLinkStyles, open: (String) -> Unit) {
    for (part in content) {
        when (part) {
            is Inline.Text -> append(part.text)
            is Inline.Code -> withStyle(code) { append(part.text) }
            is Inline.FileReference -> withStyle(code) { append(part.text) }
            is Inline.Strong -> withStyle(SpanStyle(fontWeight = FontWeight.Bold)) { append(part.children, code, link, open) }
            is Inline.Emphasis -> withStyle(SpanStyle(fontStyle = FontStyle.Italic)) { append(part.children, code, link, open) }
            is Inline.Link -> withLink(LinkAnnotation.Url(part.url, link) { open(part.url) }) { append(part.text) }
            Inline.Break -> append('\n')
        }
    }
}

/** Opens web links; a phone without a browser gets a message instead of a crash. */
@Composable
fun rememberLinkOpener(): (String) -> Unit {
    val handler = LocalUriHandler.current
    val app = LocalApp.current
    return remember(handler, app) {
        { url ->
            try {
                handler.openUri(url)
            } catch (_: IllegalArgumentException) {
                app.toasts.error("No app on this ${app.platform.device.word} can open $url")
            }
        }
    }
}
