package dev.creso.edit.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.unit.dp

/** Line icons (24 × 24, stroke 2). */
object Icons {
    val Settings = icon(
        "M15 12a3 3 0 1 1-6 0a3 3 0 1 1 6 0",
        "M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 " +
            "1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06" +
            "a2 2 0 0 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09" +
            "A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 " +
            "1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33" +
            "l.06-.06a2 2 0 0 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 " +
            "0 4h-.09a1.65 1.65 0 0 0-1.51 1z",
    )
    val Chat = icon("M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z")
    val Archive = icon(
        "M3 4h18a1 1 0 0 1 1 1v3a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1z",
        "M4 9v9a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9", "M10 13h4",
    )
    val Bookmark = icon(BOOKMARK)
    val BookmarkFilled = icon(BOOKMARK, filled = true)
    val Git = icon("M6 3v12", "M21 6a3 3 0 1 1-6 0a3 3 0 1 1 6 0", "M9 18a3 3 0 1 1-6 0a3 3 0 1 1 6 0", "M18 9a9 9 0 0 1-9 9")
    val Sliders = icon(
        "M4 21v-7M4 10V3M12 21v-9M12 8V3M20 21v-5M20 12V3", "M1 14h6M9 8h6M17 16h6",
    )
    val Pilot = icon("M6 4L20 12L6 20z")
    val Routines = icon("M5 4h14a2 2 0 0 1 2 2v13a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2z", "M16 2v4M8 2v4M3 10h18", "M12 14v3l2 1")
    val Plus = icon("M12 5v14M5 12h14")
    val Usage = icon("M4.9 19a10 10 0 1 1 14.2 0", "M12 14l4-5")
    val Sidebar = icon("M4 4h16a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2z", "M9 4v16")
    val Back = icon("M15 18L9 12L15 6")
    val Down = icon("M6 9L12 15L18 9")
    val Right = icon("M9 6L15 12L9 18")
    val Close = icon("M6 6L18 18M18 6L6 18")
    val Search = icon("M18 11a7 7 0 1 1-14 0a7 7 0 1 1 14 0", "M20 20l-4-4")
    val Clock = icon("M22 12a10 10 0 1 1-20 0a10 10 0 1 1 20 0", "M12 6v6l4 2")
    val Terminal = icon("M4 17l6-6-6-6", "M12 19h8")
    val File = icon("M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z", "M14 2v6h6")
    val Folder = icon("M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z")
    val Skill = icon("M12 3l2.5 6.5L21 12l-6.5 2.5L12 21l-2.5-6.5L3 12l6.5-2.5z")
    val Live = icon("M4 10v4M8 6v12M12 3v18M16 7v10M20 10v4")
    val Speaker = icon("M11 5L6 9H2v6h4l5 4z", "M15.5 8.5a5 5 0 0 1 0 7", "M19 5a10 10 0 0 1 0 14")
    val Microphone = icon("M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3z", "M19 10v2a7 7 0 0 1-14 0v-2", "M12 19v3")
    val MicrophoneOff = icon(
        "M2 2l20 20", "M9 9v3a3 3 0 0 0 5.1 2.1M15 9.3V5a3 3 0 0 0-5.9-.7",
        "M17 16.9A7 7 0 0 1 5 12v-2M19 10v2a7 7 0 0 1-.1 1.2", "M12 19v3",
    )
    val HangUp = icon("M3 12.6c5-5 13-5 18 0l-2 2.5l-3.5-1.5V11.1c-2.2-.8-4.8-.8-7 0v2.5L5 15.1z", filled = true)
    val Hand = icon(
        "M18 11V6a2 2 0 0 0-4 0", "M14 10V4a2 2 0 0 0-4 0v2", "M10 10.5V6a2 2 0 0 0-4 0v8",
        "M18 8a2 2 0 1 1 4 0v6a8 8 0 0 1-8 8h-2c-2.8 0-4.5-.86-5.99-2.34l-3.6-3.6a2 2 0 0 1 2.83-2.82L7 15",
    )
    val Send = icon("M12 19V5", "M5 12l7-7 7 7")
    val Play = icon("M6 4L20 12L6 20z", filled = true)
    val Pause = icon("M6 4h4v16H6z", "M14 4h4v16h-4z", filled = true)
    val Stop = icon("M7 7h10v10H7z", filled = true)
    val Camera = icon(
        "M23 19a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4l2-3h6l2 3h4a2 2 0 0 1 2 2z",
        "M16 13a4 4 0 1 1-8 0a4 4 0 1 1 8 0",
    )
    val Photo = icon(
        "M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z",
        "M10 8.5a1.5 1.5 0 1 1-3 0a1.5 1.5 0 1 1 3 0", "M21 15l-5-5L5 21",
    )
    val Computer = icon("M4 4h16a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2z", "M8 21h8M12 17v4")
    val Scan = icon("M3 8V5a2 2 0 0 1 2-2h3M16 3h3a2 2 0 0 1 2 2v3M21 16v3a2 2 0 0 1-2 2h-3M8 21H5a2 2 0 0 1-2-2v-3", "M7 12h10")
    val More = icon(
        "M6 12a1 1 0 1 1-2 0a1 1 0 1 1 2 0", "M13 12a1 1 0 1 1-2 0a1 1 0 1 1 2 0", "M20 12a1 1 0 1 1-2 0a1 1 0 1 1 2 0",
    )
    val Edit = icon("M12 20h9", "M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4z")
    val Trash = icon("M3 6h18", "M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6", "M9 6V4a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2")
    val Check = icon("M20 6L9 17L4 12")
    val Copy = icon(
        "M11 9h9a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2h-9a2 2 0 0 1-2-2v-9a2 2 0 0 1 2-2z",
        "M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1",
    )
    val Share = icon("M4 12v8a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-8", "M16 6l-4-4-4 4", "M12 2v13")
    val Paste = icon(
        "M9 2h6a1 1 0 0 1 1 1v2a1 1 0 0 1-1 1H9a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1z",
        "M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2",
    )
    val Refresh = icon("M23 4v6h-6", "M20.5 15a9 9 0 1 1-2.1-9.4L23 10")
}

private const val BOOKMARK = "M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z"

private fun icon(vararg paths: String, filled: Boolean = false): ImageVector {
    val builder = ImageVector.Builder(
        defaultWidth = 24.dp,
        defaultHeight = 24.dp,
        viewportWidth = 24f,
        viewportHeight = 24f,
    )
    val ink = SolidColor(Color.Black)
    for (path in paths) {
        builder.addPath(
            pathData = addPathNodes(path),
            fill = ink.takeIf { filled },
            stroke = ink,
            strokeLineWidth = 2f,
            strokeLineCap = StrokeCap.Round,
            strokeLineJoin = StrokeJoin.Round,
        )
    }
    return builder.build()
}
