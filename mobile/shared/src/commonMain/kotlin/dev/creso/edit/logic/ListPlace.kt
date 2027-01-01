package dev.creso.edit.logic

/**
 * Whether a list whose rows changed from [old] to [new] stays at its place instead of following the
 * row at [first], the first one on the screen. A lazy list follows that row by itself, which is right
 * in the middle of the list. At the top it would push the row that moved there out of sight, and a
 * first row that moves to the top would take the list along.
 */
fun staysInPlace(old: List<String>, new: List<String>, first: Int): Boolean {
    if (old == new) return false
    if (first == 0) return true
    val row = old.getOrNull(first) ?: return false
    val place = new.indexOf(row)
    if (place < 0) return false
    val above = old.subList(0, first).toSet()
    return new.subList(place + 1, new.size).any { it in above }
}
