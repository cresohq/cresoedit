package dev.creso.edit.logic

import kotlin.test.Test
import kotlin.test.assertEquals

class LicensesTest {
    @Test
    fun joinsTheLinesOfAParagraph() {
        val text = "Permission is hereby granted, free of charge, to any person obtaining a copy\nof this software.\n\n\nTHE END"
        assertEquals(
            listOf("Permission is hereby granted, free of charge, to any person obtaining a copy of this software.", "THE END"),
            Licenses.paragraphs(text),
        )
    }

    @Test
    fun keepsListsAndCopyrightLinesApart() {
        val text = """
            Redistributions are permitted provided that the following conditions are met:
              * Redistributions of source code must retain the above copyright
                notice.
              2. The origin must not be misrepresented, and you must not claim it.
              (b) The third one has a letter in front of it and is long enough as well.
            Copyright (c) 2026 Somebody with a name that makes the line a long one
        """.trimIndent()
        assertEquals(
            listOf(
                "Redistributions are permitted provided that the following conditions are met:\n" +
                    "* Redistributions of source code must retain the above copyright notice.\n" +
                    "2. The origin must not be misrepresented, and you must not claim it.\n" +
                    "(b) The third one has a letter in front of it and is long enough as well.\n" +
                    "Copyright (c) 2026 Somebody with a name that makes the line a long one",
            ),
            Licenses.paragraphs(text),
        )
    }

    @Test
    fun keepsShortLinesApartFromTheTextBelow() {
        assertEquals(listOf("1. LICENSE GRANT\nSoftware License."), Licenses.paragraphs("1. LICENSE GRANT\nSoftware License."))
    }

    @Test
    fun readsCommentsAsText() {
        val text = """
             #  ---------COPYING---- BEGIN
             # ----------------------
             #  /*
             #   * Copyright (c) 1999 Somebody.
             #   *
             #   * Redistribution and use in source and binary forms, with or without
             #   * modification, are permitted.
             #   */
             # * A list after the comment
        """.trimIndent()
        assertEquals(
            listOf(
                "---------COPYING---- BEGIN",
                "Copyright (c) 1999 Somebody.",
                "Redistribution and use in source and binary forms, with or without modification, are permitted.",
                "* A list after the comment",
            ),
            Licenses.paragraphs(text),
        )
    }

    @Test
    fun dropsRulesAndCommentMarks() {
        val text = "MIT License\n===========\n # Copyright (c) 2026\n #\n # Permission is granted.\n--------\r\n"
        assertEquals(listOf("MIT License", "Copyright (c) 2026", "Permission is granted."), Licenses.paragraphs(text))
    }
}
