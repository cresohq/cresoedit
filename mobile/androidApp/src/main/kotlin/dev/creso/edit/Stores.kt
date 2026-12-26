package dev.creso.edit

import android.content.Context
import android.content.SharedPreferences
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.core.content.edit
import dev.creso.edit.platform.KeyValueStore
import dev.creso.edit.platform.Secret
import dev.creso.edit.platform.SecretStore
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.security.ProviderException
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

class PreferencesStore(context: Context) : KeyValueStore {
    private val preferences: SharedPreferences = context.getSharedPreferences("settings", Context.MODE_PRIVATE)

    override fun get(key: String): String? = preferences.getString(key, null)

    override fun set(key: String, value: String?) = preferences.edit { putString(key, value) }
}

/** Encrypts secrets with an AES key that never leaves the Android Keystore. */
class KeystoreSecretStore(context: Context) : SecretStore {
    private val preferences: SharedPreferences = context.getSharedPreferences("secrets", Context.MODE_PRIVATE)

    override fun get(key: String): Secret {
        val stored = preferences.getString(key, null) ?: return Secret.Gone
        return try {
            val bytes = Base64.decode(stored, Base64.NO_WRAP)
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, secretKey(), GCMParameterSpec(TAG_BITS, bytes, 0, IV_BYTES))
            cipher.updateAAD(key.encodeToByteArray())
            Secret.Known(cipher.doFinal(bytes, IV_BYTES, bytes.size - IV_BYTES).decodeToString())
        } catch (_: KeyPermanentlyInvalidatedException) {
            Secret.Gone
        } catch (_: AEADBadTagException) {
            // Encrypted with a key that no longer exists.
            Secret.Gone
        } catch (_: IllegalArgumentException) {
            Secret.Gone
        } catch (_: GeneralSecurityException) {
            Secret.Unreadable
        } catch (_: ProviderException) {
            // The Keystore service did not answer.
            Secret.Unreadable
        }
    }

    override fun set(key: String, value: String?): Boolean {
        if (value == null) {
            preferences.edit { remove(key) }
            return true
        }
        return try {
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.ENCRYPT_MODE, secretKey())
            // Ties the token to its computer, so entries cannot be swapped.
            cipher.updateAAD(key.encodeToByteArray())
            val encrypted = cipher.iv + cipher.doFinal(value.encodeToByteArray())
            preferences.edit { putString(key, Base64.encodeToString(encrypted, Base64.NO_WRAP)) }
            true
        } catch (_: GeneralSecurityException) {
            false
        } catch (_: ProviderException) {
            false
        }
    }

    @Synchronized
    private fun secretKey(): SecretKey {
        val keystore = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        (keystore.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
        generator.init(
            KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(KEY_BITS)
                .build(),
        )
        return generator.generateKey()
    }

    private companion object {
        const val KEYSTORE = "AndroidKeyStore"
        const val ALIAS = "tokens"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val KEY_BITS = 256
        const val TAG_BITS = 128
        const val IV_BYTES = 12
    }
}
