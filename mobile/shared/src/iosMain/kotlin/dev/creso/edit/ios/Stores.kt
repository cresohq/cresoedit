package dev.creso.edit.ios

import dev.creso.edit.platform.KeyValueStore
import dev.creso.edit.platform.Secret
import dev.creso.edit.platform.SecretStore
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.alloc
import kotlinx.cinterop.memScoped
import kotlinx.cinterop.ptr
import kotlinx.cinterop.value
import kotlinx.serialization.builtins.MapSerializer
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.json.Json
import platform.CoreFoundation.CFStringRef
import platform.CoreFoundation.CFTypeRefVar
import platform.CoreFoundation.kCFBooleanTrue
import platform.Foundation.CFBridgingRelease
import platform.Foundation.NSApplicationSupportDirectory
import platform.Foundation.NSData
import platform.Foundation.NSDataWritingAtomic
import platform.Foundation.NSFileManager
import platform.Foundation.NSURL
import platform.Foundation.NSURLIsExcludedFromBackupKey
import platform.Foundation.NSUserDomainMask
import platform.Foundation.dataWithContentsOfURL
import platform.Foundation.writeToURL
import platform.Security.SecItemAdd
import platform.Security.SecItemCopyMatching
import platform.Security.SecItemDelete
import platform.Security.SecItemUpdate
import platform.Security.errSecItemNotFound
import platform.Security.errSecSuccess
import platform.Security.kSecAttrAccessGroup
import platform.Security.kSecAttrAccessible
import platform.Security.kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
import platform.Security.kSecAttrAccessibleWhenUnlockedThisDeviceOnly
import platform.Security.kSecAttrAccount
import platform.Security.kSecAttrService
import platform.Security.kSecClass
import platform.Security.kSecClassGenericPassword
import platform.Security.kSecReturnData
import platform.Security.kSecValueData

/**
 * Settings in one small file, in a folder that backups skip. `UserDefaults` would be part of them.
 * Used on the main thread only.
 */
@OptIn(ExperimentalForeignApi::class)
class FileStore(private val file: NSURL) : KeyValueStore {
    /** Whether the app starts for the first time on this phone. */
    val isNew: Boolean = file.path?.let { !NSFileManager.defaultManager.fileExistsAtPath(it) } ?: true

    private val values: MutableMap<String, String> = read().toMutableMap()

    override fun get(key: String): String? = values[key]

    override fun set(key: String, value: String?) {
        if (values[key] == value) return
        if (value == null) values.remove(key) else values[key] = value
        write()
    }

    /** Creates the file, so that the next start is not the first one. */
    fun write() {
        Json.encodeToString(VALUES, values).encodeToByteArray().toNSData()
            .writeToURL(file, NSDataWritingAtomic, null)
    }

    private fun read(): Map<String, String> = try {
        NSData.dataWithContentsOfURL(file)?.let { Json.decodeFromString(VALUES, it.toByteArray().decodeToString()) }
    } catch (_: IllegalArgumentException) {
        // Damaged JSON; not every case is a SerializationException.
        null
    } ?: emptyMap()

    companion object {
        private val VALUES = MapSerializer(String.serializer(), String.serializer())

        fun open(): FileStore {
            val files = NSFileManager.defaultManager
            val support = files.URLsForDirectory(NSApplicationSupportDirectory, NSUserDomainMask).first() as NSURL
            // Saving replaces the file, so the folder carries the mark that keeps it out of backups.
            val folder = support.URLByAppendingPathComponent("NotInBackups", isDirectory = true) ?: support
            files.createDirectoryAtURL(folder, withIntermediateDirectories = true, attributes = null, error = null)
            folder.setResourceValue(true, NSURLIsExcludedFromBackupKey, null)
            return FileStore(folder.URLByAppendingPathComponent("settings.json") ?: folder)
        }
    }
}

/**
 * Secrets in the Keychain, never part of backups. Access tokens are readable while the phone is unlocked.
 * What the extension needs as well is in the [group] both belong to, and readable from the first
 * unlock on: notifications also arrive while the phone is locked.
 */
@OptIn(ExperimentalForeignApi::class)
class KeychainStore(
    private val service: String = "dev.creso.edit.tokens",
    private val group: String? = null,
) : SecretStore {
    private val readable =
        if (group == null) kSecAttrAccessibleWhenUnlockedThisDeviceOnly else kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly

    override fun get(key: String): Secret = memScoped {
        val found = alloc<CFTypeRefVar>()
        val status = withDictionary(entry(key) + (kSecReturnData to kCFBooleanTrue)) { SecItemCopyMatching(it, found.ptr) }
        when (status) {
            errSecSuccess -> (CFBridgingRelease(found.value) as? NSData)
                ?.let { Secret.Known(it.toByteArray().decodeToString()) } ?: Secret.Gone
            errSecItemNotFound -> Secret.Gone
            // The phone is locked, or the Keychain does not answer now.
            else -> Secret.Unreadable
        }
    }

    override fun set(key: String, value: String?): Boolean {
        if (value == null) return delete(entry(key))
        val content = mapOf<CFStringRef?, Any?>(
            kSecValueData to value.encodeToByteArray().toNSData(),
            kSecAttrAccessible to readable,
        )
        val updated = withDictionary(entry(key)) { found -> withDictionary(content) { SecItemUpdate(found, it) } }
        if (updated != errSecItemNotFound) return updated == errSecSuccess
        return withDictionary(entry(key) + content) { SecItemAdd(it, null) } == errSecSuccess
    }

    /** Removes every token. */
    fun clear(): Boolean = delete(all())

    private fun delete(what: Map<CFStringRef?, Any?>): Boolean =
        withDictionary(what) { SecItemDelete(it) }.let { it == errSecSuccess || it == errSecItemNotFound }

    private fun all(): Map<CFStringRef?, Any?> {
        val all = mapOf<CFStringRef?, Any?>(kSecClass to kSecClassGenericPassword, kSecAttrService to service)
        return if (group == null) all else all + (kSecAttrAccessGroup to group)
    }

    private fun entry(key: String): Map<CFStringRef?, Any?> = all() + (kSecAttrAccount to key)
}
