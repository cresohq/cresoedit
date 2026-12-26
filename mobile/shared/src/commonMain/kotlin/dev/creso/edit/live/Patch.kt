package dev.creso.edit.live

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.intOrNull

/** A patch that does not belong to the value it was applied to. */
class PatchMismatchException(message: String) : Exception(message)

/**
 * Returns [value] with a patch from the computer applied (format:
 * `crates/creso-remote/src/live/patch.rs`). Unchanged parts stay the same objects, which is how
 * [ChatDecoder] recognizes them.
 */
fun applyPatch(value: JsonElement?, patch: JsonElement): JsonElement {
    val shape = patch as? JsonObject ?: mismatch("not a patch")
    shape["v"]?.let { return it }
    shape["a"]?.let { return JsonPrimitive(text(value) + text(it)) }
    shape["o"]?.let { return patchObject(value, it, shape["x"]) }
    shape["l"]?.let { return patchList(value, it, shape["n"]) }
    mismatch("unknown patch")
}

private fun patchObject(value: JsonElement?, changed: JsonElement, removed: JsonElement?): JsonObject {
    val next = LinkedHashMap(value as? JsonObject ?: mismatch("expected an object"))
    (removed as? JsonArray)?.forEach { next.remove(text(it)) }
    val entries = changed as? JsonObject ?: mismatch("expected changed keys")
    for ((key, entry) in entries) next[key] = applyPatch(next[key], entry)
    return JsonObject(next)
}

private fun patchList(value: JsonElement?, changed: JsonElement, length: JsonElement?): JsonArray {
    val old = value as? JsonArray ?: mismatch("expected a list")
    val size = (length as? JsonPrimitive)?.intOrNull ?: mismatch("expected a length")
    val next = old.take(size).toMutableList()
    for (item in changed as? JsonArray ?: mismatch("expected changed entries")) {
        val pair = item as? JsonArray ?: mismatch("expected an entry")
        val index = (pair.getOrNull(0) as? JsonPrimitive)?.intOrNull ?: mismatch("expected an index")
        val patched = applyPatch(next.getOrNull(index), pair.getOrNull(1) ?: mismatch("expected a patch"))
        when {
            index in next.indices -> next[index] = patched
            index == next.size -> next.add(patched)
            else -> mismatch("a gap in the list")
        }
    }
    if (next.size != size) mismatch("wrong list length")
    return JsonArray(next)
}

private fun text(value: JsonElement?): String =
    (value as? JsonPrimitive)?.takeIf { it.isString && it !is JsonNull }?.content
        ?: mismatch("expected a string")

private fun mismatch(reason: String): Nothing = throw PatchMismatchException(reason)
