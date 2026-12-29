package dev.creso.edit.logic

/** Which addresses of files from other apps may be read. */
object SharedAddress {
    /**
     * Whether [scheme] and [authority] belong to another app. Any app can name any address, and this
     * app may read its own files: without the check it would put them into a chat for others.
     * [own] are the authorities of this app. Android ignores a user in front of an authority
     * (`10@example.files`), so that does not hide one.
     */
    fun isForeign(scheme: String?, authority: String?, own: Set<String>): Boolean =
        scheme == "content" && !authority.isNullOrEmpty() && authority.substringAfterLast('@') !in own
}
