package dev.creso.edit.logic

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs

class MarkdownTest {
    private val fileUri = "file:///Users/dev/cresoedit/crates/creso-projects/src/symbols/resolve.rs#L129-L198"

    private fun line(markdown: String): List<Inline> =
        assertIs<MarkdownBlock.Paragraph>(Markdown.parse(markdown).single()).content

    private fun text(text: String) = listOf(Inline.Text(text))

    @Test
    fun bareFileReferencesKeepThePunctuationAroundThem() {
        val reference = Inline.FileReference("resolve.rs:129–198")
        assertEquals(listOf(Inline.Text("See ("), reference, Inline.Text(").")), line("See ($fileUri)."))
        assertEquals(listOf(reference, Inline.Text(",")), line("$fileUri,"))
    }

    @Test
    fun fileReferencesKeepLabelsAndShowLinesWithFilenames() {
        assertEquals(
            listOf<Inline>(Inline.Strong(listOf(Inline.FileReference("resolve.rs:129–198")))),
            line("**[`resolve.rs`]($fileUri)**"),
        )
        assertEquals(
            listOf<Inline>(Inline.FileReference("See the implementation")),
            line("[See the implementation]($fileUri)"),
        )
    }

    @Test
    fun fileReferencesSupportEscapesAndAngleBrackets() {
        assertEquals(listOf<Inline>(Inline.FileReference("project notes.md:7")), line("<file:///work/project%20notes.md#L7>"))
        assertEquals(
            listOf<Inline>(Inline.FileReference("project notes.md:7")),
            line("[project notes.md](<file:///work/project notes.md#L7>)"),
        )
        assertEquals(listOf<Inline>(Inline.FileReference("%FF.md")), line("file:///work/%FF.md"))
    }

    @Test
    fun webLinksAndInlineCodeStayWhatTheyAre() {
        assertEquals(
            listOf(
                Inline.Link("Docs", "https://example.com/docs"),
                Inline.Text(" "),
                Inline.Link("http://example.com", "http://example.com"),
                Inline.Text(" "),
                Inline.Code(fileUri),
            ),
            line("[Docs](https://example.com/docs) http://example.com `$fileUri`"),
        )
    }

    @Test
    fun otherLinkTargetsAreNotOpened() {
        assertEquals(text("[x](javascript:alert)"), line("[x](javascript:alert)"))
    }

    @Test
    fun numberedTaskListsShowTheirStates() {
        val list = assertIs<MarkdownBlock.Items>(Markdown.parse("3) Setup\n4) [X] **Implement**\n5) [ ] Verify").single())
        assertEquals(3, list.start)
        assertEquals(listOf(null, true, false), list.items.map { it.checked })
        assertEquals(listOf<Inline>(Inline.Strong(text("Implement"))), list.items[1].content)
    }

    @Test
    fun nestedTasksAndTheirNextLinesStayUnderTheirItem() {
        val blocks = Markdown.parse("- [x] Parent\n\n  - [ ] Child\n    More detail\n- [ ] Next sibling\n\nAfter")
        val list = assertIs<MarkdownBlock.Items>(blocks[0])
        val (parent, sibling) = list.items
        assertEquals(text("Parent"), parent.content)
        val child = assertIs<MarkdownBlock.Items>(parent.nested.single()).items.single()
        assertEquals(false, child.checked)
        assertEquals(listOf(Inline.Text("Child"), Inline.Break, Inline.Text("More detail")), child.content)
        assertEquals(text("Next sibling"), sibling.content)
        assertEquals(MarkdownBlock.Paragraph(text("After")), blocks[1])
    }

    @Test
    fun unfinishedMarkdownKeepsRendering() {
        assertEquals(text("# "), line("# "))
        assertEquals(
            listOf<MarkdownBlock>(MarkdownBlock.Code("rust", "fn main()")),
            Markdown.parse("```rust title=main.rs\nfn main()"),
        )
        val (code, list) = Markdown.parse("````md\n```\n- [x] Literal\n````\n- [ ] Task")
        assertEquals(MarkdownBlock.Code("md", "```\n- [x] Literal"), code)
        assertEquals(false, assertIs<MarkdownBlock.Items>(list).items.single().checked)
        assertEquals(emptyList(), Markdown.parse(""))
    }

    @Test
    fun codeInsideListItemsIsACodeBlock() {
        val list = assertIs<MarkdownBlock.Items>(
            Markdown.parse("1. Run:\n   ```sh\n   if a\n     b\n\n   ```\n   Then wait\n   a bit.\n\n2. Next:\n\n    ~~~\n    c\n    ~~~\n\n   Done").single(),
        )
        val (first, second) = list.items
        assertEquals(text("Run:"), first.content)
        assertEquals(
            listOf(
                MarkdownBlock.Code("sh", "if a\n  b\n"),
                MarkdownBlock.Paragraph(listOf(Inline.Text("Then wait"), Inline.Break, Inline.Text("a bit."))),
            ),
            first.nested,
        )
        assertEquals(text("Next:"), second.content)
        assertEquals(listOf(MarkdownBlock.Code("code", "c"), MarkdownBlock.Paragraph(text("Done"))), second.nested)
    }

    @Test
    fun codeCanStartOnTheMarkerLineOrInANestedItem() {
        val list = assertIs<MarkdownBlock.Items>(
            Markdown.parse("- ```sh\n  a\n  ```\n- [ ] Task\n  - Child\n    ```\n    - b\n    ```\n- Last\n  ```sh\n  streamed").single(),
        )
        val (code, task, last) = list.items
        assertEquals(emptyList(), code.content)
        assertEquals(listOf<MarkdownBlock>(MarkdownBlock.Code("sh", "a")), code.nested)
        assertEquals(false, task.checked)
        val child = assertIs<MarkdownBlock.Items>(task.nested.single()).items.single()
        assertEquals(listOf<MarkdownBlock>(MarkdownBlock.Code("code", "- b")), child.nested)
        assertEquals(listOf<MarkdownBlock>(MarkdownBlock.Code("sh", "streamed")), last.nested)
    }

    @Test
    fun tablesFillMissingCells() {
        val table = assertIs<MarkdownBlock.Table>(Markdown.parse("| A | B |\n|---|:--:|\n| 1 |\n| 2 | `x` |").single())
        assertEquals(listOf(text("A"), text("B")), table.header)
        assertEquals(listOf(listOf(text("1"), emptyList()), listOf(text("2"), listOf(Inline.Code("x")))), table.rows)
    }

    @Test
    fun quotesRulesAndHeadings() {
        assertEquals(
            listOf(
                MarkdownBlock.Heading(2, text("Title")),
                MarkdownBlock.Quote(listOf(Inline.Text("a"), Inline.Break, Inline.Text("b"))),
                MarkdownBlock.Rule,
            ),
            Markdown.parse("## Title\n> a\n> b\n\n---"),
        )
    }

    @Test
    fun everyPrefixOfAStreamedMessageCanBeRead() {
        val message = "# T\n\n- [ ] a\n  1. **b** `c`\n     ```sh\n     d\n     ```\n\n| x | y |\n|--|--|\n| 1 | 2 |\n\n> q\n\n```kt\nval a\n```\n[l](http://a.b)"
        for (end in 0..message.length) Markdown.parse(message.take(end))
    }
}
