package dev.creso.edit.logic

import java.io.File
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/** The license texts in the app are complete and match those of the repository. */
class LicenseFilesTest {
    private val repository = File(checkNotNull(System.getProperty("creso.repository")))
    private val folder = File(repository, "mobile/shared/src/commonMain/composeResources/files/licenses")
    private val notices = Licenses.app + Licenses.parts.flatMap { it.second }

    @Test
    fun everyNoticeHasItsTextAndEveryTextIsShown() {
        val files = checkNotNull(folder.list()).map { it.removeSuffix(".txt") }
        assertEquals(files.toSet(), notices.map { it.file }.toSet())
        for (file in files) assertTrue(Licenses.paragraphs(File(folder, "$file.txt").readText()).isNotEmpty(), file)
    }

    @Test
    fun theAppShowsTheTextsOfTheRepository() {
        for ((copy, original) in listOf("cresoedit" to "mobile/LICENSE", "gpl-3.0" to "LICENSE", "lucide" to "licenses/Lucide.txt")) {
            assertEquals(File(repository, original).readText(), File(folder, "$copy.txt").readText(), original)
        }
    }
}
