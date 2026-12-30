package dev.creso.edit.logic

import java.security.GeneralSecurityException
import javax.crypto.Cipher
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec
import kotlin.io.encoding.Base64

/** A notification from [computer]. [message] is `null` when this app is too old for its format. */
class ReadNotification(val computer: String, val isMuted: Boolean, val message: NotificationMessage?)

/**
 * Decrypts what a computer sent. It does not say which computer it was: only the key of the right
 * one fits. `null` when none does. The iPhone does the same in its extension, in Swift.
 */
fun NotificationKeys.read(encrypted: String): ReadNotification? {
    val bytes = decoded(encrypted) ?: return null
    return computers.firstNotNullOfOrNull { (computer, key) ->
        decrypt(bytes, key.key)?.let { ReadNotification(computer, key.muted, NotificationMessage.parse(it)) }
    }
}

private fun decrypt(bytes: ByteArray, key: String): String? {
    val secret = decoded(key) ?: return null
    if (bytes.size <= NONCE_BYTES || secret.isEmpty()) return null
    return try {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, SecretKeySpec(secret, "AES"), GCMParameterSpec(TAG_BITS, bytes, 0, NONCE_BYTES))
        cipher.updateAAD(NotificationMessage.PURPOSE.encodeToByteArray())
        cipher.doFinal(bytes, NONCE_BYTES, bytes.size - NONCE_BYTES).decodeToString()
    } catch (_: GeneralSecurityException) {
        null
    }
}

private fun decoded(text: String): ByteArray? = try {
    Base64.UrlSafe.withPadding(Base64.PaddingOption.ABSENT_OPTIONAL).decode(text)
} catch (_: IllegalArgumentException) {
    null
}

private const val NONCE_BYTES = 12
private const val TAG_BITS = 128
